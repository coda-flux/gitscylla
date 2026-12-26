//! Finding text and commits, scrolling a diff, and the dividers inside panels, in a real window.

use super::mouse_tests::{bounds, click};
use super::panel_tests::drag;
use super::state_tests::Fixture;
use super::window_tests::{keys, open, settle, started, type_text, with, Win};
use crate::*;
use git::ops_tests::commit_file;
use gpui::TestAppContext;

fn height(win: Win, cx: &mut TestAppContext, read: fn(&Preferences) -> f32) -> f32 {
    with(win, cx, |app| read(&app.session.preferences))
}

/// Opens the repository with only the first page of commits.
fn open_lazily(cx: &mut TestAppContext, repo: &Fixture) -> Win {
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.session.preferences.show_all_commits = false;
        app.session.preferences.lazy_load_commits = true;
        app.session.preferences.initial_commits = 500;
        app.start("Reload graph", app.repo.root.clone(), vec![], true);
    });
    settle(win, cx);
    win
}

/// `main` with `count` more commits on top of the first one, whose branch is called `old`.
fn long_history(count: usize) -> Fixture {
    use std::io::Write;
    let repo = started();
    repo.git(&["branch", "old"]);
    let head = repo.git(&["rev-parse", "HEAD"]);
    let mut input = String::new();
    for n in 1..=count {
        let from = if n == 1 { format!("from {head}\n") } else { String::new() };
        let subject = format!("commit {n}");
        input += &format!(
            "commit refs/heads/main\ncommitter T <t@example.com> {} +0000\ndata {}\n{subject}\n{from}\n",
            1_800_000_000 + n,
            subject.len()
        );
    }
    let mut child = std::process::Command::new("git")
        .args(["-C", &repo.root, "fast-import", "--quiet", "--force"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    assert!(child.wait().unwrap().success());
    repo
}

#[test]
fn older_commits_load_in_steps_and_stay_loaded() {
    let repo = long_history(900);
    let cx = &mut TestAppContext::single();
    let win = open_lazily(cx, &repo);
    let loaded = |cx: &mut TestAppContext| with(win, cx, |app| (app.repo.commits.len(), app.repo.has_more_commits));
    let (first, more) = loaded(cx);
    assert!(first < 901 && more, "{first}");
    let chosen = with(win, cx, |app| {
        app.select_commit(5);
        app.repo.commits[5].id.clone()
    });
    let step = git::HISTORY_PAGE_SIZE;
    with(win, cx, App::load_older_commits);
    settle(win, cx);
    assert_eq!(loaded(cx).0, first + step);
    // A refresh and a new commit keep what was loaded and what was selected.
    commit_file(&repo.root, "new.txt", "n\n", "newest");
    with(win, cx, |app| app.start("Refresh", app.repo.root.clone(), vec![], true));
    settle(win, cx);
    with(win, cx, |app| {
        assert_eq!(app.repo.commits[0].subject, "newest");
        assert!(app.repo.commits.len() >= first + step, "{}", app.repo.commits.len());
        assert_eq!(app.repo.commits[app.selected.unwrap()].id, chosen);
    });
    while loaded(cx).1 {
        with(win, cx, App::load_older_commits);
        settle(win, cx);
    }
    with(win, cx, |app| {
        assert_eq!(app.repo.commits.len(), 902);
        assert_eq!(app.repo.commits.last().unwrap().subject, "one");
        app.load_older_commits();
        assert!(app.task.is_none(), "there is nothing left to load");
    });
}

#[test]
fn clicking_a_branch_that_is_not_loaded_says_so() {
    let repo = long_history(900);
    let cx = &mut TestAppContext::single();
    let win = open_lazily(cx, &repo);
    let row = with(win, cx, |app| app.repo.branches.iter().position(|b| b == "old").unwrap());
    click(win, cx, &format!("LOCAL-{row}"));
    with(win, cx, |app| {
        assert!(app.selected.is_none());
        assert!(app.error && app.notice.contains("older commits"), "{}", app.notice);
        app.error = false;
    });
    while with(win, cx, |app| app.repo.has_more_commits) {
        with(win, cx, App::load_older_commits);
        settle(win, cx);
    }
    click(win, cx, &format!("LOCAL-{row}"));
    with(win, cx, |app| {
        assert!(!app.error, "{}", app.notice);
        assert_eq!(app.repo.commits[app.selected.unwrap()].subject, "one");
    });
}

#[test]
fn a_branch_and_a_tag_with_one_name_go_to_their_own_commits() {
    let repo = started();
    repo.git(&["tag", "v1"]);
    commit_file(&repo.root, "b.txt", "b\n", "second");
    repo.git(&["branch", "v1"]);
    commit_file(&repo.root, "c.txt", "c\n", "third");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.sidebar_sections.insert("TAGS"));
    let row = with(win, cx, |app| app.repo.branches.iter().position(|b| b == "v1").unwrap());
    for (id, subject) in [(format!("LOCAL-{row}"), "second"), ("TAGS-0".to_string(), "one")] {
        click(win, cx, &id);
        with(win, cx, |app| assert_eq!(app.repo.commits[app.selected.unwrap()].subject, subject, "{id}"));
    }
}

/// `long.txt` has 400 lines, some changed. `other.txt` is short and changed too.
fn long_diff() -> Fixture {
    let repo = started();
    let text = |mark: &str| (1..=400).map(|n| if n % 100 == 0 { format!("Needle {n} {mark}\n") } else { format!("line {n}\n") }).collect::<String>();
    commit_file(&repo.root, "long.txt", &text("old"), "long");
    commit_file(&repo.root, "other.txt", &"same\n".repeat(400), "other");
    repo.write("long.txt", &text("new"));
    repo.write("other.txt", &format!("{}changed\n", "same\n".repeat(399)));
    repo
}

#[test]
fn searching_a_file_steps_through_matches_both_ways() {
    let repo = long_diff();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.select_file("long.txt".into(), false);
        app.show_selected_file();
    });
    settle(win, cx);
    keys(win, cx, "cmd-f");
    type_text(win, cx, "needle");
    let at = |cx: &mut TestAppContext| with(win, cx, |app| app.diff_search_match.map(|row| row + 1));
    for (key, line) in [("enter", 100), ("enter", 200), ("shift-enter", 100), ("shift-enter", 400), ("enter", 100)] {
        keys(win, cx, key);
        assert_eq!(at(cx), Some(line), "{key}");
    }
    click(win, cx, "diff-find-close");
    keys(win, cx, "cmd-f");
    type_text(win, cx, "needle");
    keys(win, cx, "shift-enter");
    assert_eq!(at(cx), Some(400), "going back starts from the end");
    // Another view or file has other rows, so the old match no longer applies.
    keys(win, cx, "enter");
    with(win, cx, |app| app.select_file("other.txt".into(), false));
    settle(win, cx);
    assert_eq!(at(cx), None);
    with(win, cx, |app| {
        app.editing = Some(Field::DiffSearch);
        app.diff_search = "absent".into();
    });
    keys(win, cx, "enter");
    assert_eq!(at(cx), None);
}

#[test]
fn the_overview_ruler_scrolls_the_whole_file() {
    let repo = started();
    let text = |mark: &str| (1..=4000).map(|n| if n % 100 == 0 { format!("{n} {mark}\n") } else { format!("line {n}\n") }).collect::<String>();
    commit_file(&repo.root, "huge.txt", &text("old"), "huge");
    repo.write("huge.txt", &text("new"));
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    for minimap in [true, false] {
        with(win, cx, |app| {
            app.session.preferences.show_minimap = minimap;
            app.session.diff_layout = DiffLayout::Split;
            app.select_file("huge.txt".into(), false);
        });
        settle(win, cx);
        let top = |cx: &mut TestAppContext| with(win, cx, |app| app.comparison_list.logical_scroll_top().item_ix);
        let rows = with(win, cx, |app| app.comparison_list.item_count());
        assert!(rows >= 4000, "{rows}");
        drag(win, cx, "diff-overview-ruler", (0., 900.));
        let end = top(cx);
        assert!(end + 80 > rows && end < rows, "{end} of {rows}");
        drag(win, cx, "diff-overview-ruler", (0., -900.));
        assert_eq!(top(cx), 0, "minimap {minimap}");
        with(win, cx, |app| assert!(app.dragging_diff_ruler.is_none()));
    }
}

#[test]
fn wrapped_rows_scroll_smoothly_to_both_ends() {
    let repo = started();
    let long = "several words that wrap ".repeat(60);
    let text = |mark: &str| (1..=900).map(|n| if n % 3 == 0 { format!("{n} {mark} {long}\n") } else { format!("line {n}\n") }).collect::<String>();
    commit_file(&repo.root, "wrap.txt", &text("old"), "wrap");
    repo.write("wrap.txt", &text("new"));
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let wheel = |cx: &mut TestAppContext, distance: f32| {
        let position = bounds(win, cx, "diff-scroll-container").unwrap().center();
        let mut window = gpui::VisualTestContext::from_window(win.into(), cx);
        window.simulate_mouse_move(position, None, gpui::Modifiers::default());
        window.simulate_event(gpui::ScrollWheelEvent { position, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-distance))), ..Default::default() });
        settle(win, cx);
    };
    for (layout, minimap, file_view) in [(DiffLayout::Split, true, false), (DiffLayout::Inline, false, false), (DiffLayout::Inline, false, true)] {
        with(win, cx, |app| {
            app.session.preferences.word_wrap = true;
            app.session.preferences.show_minimap = minimap;
            app.session.diff_layout = layout;
            app.select_file("wrap.txt".into(), false);
            if file_view {
                app.file_view = true;
                app.show_selected_file();
            }
        });
        settle(win, cx);
        let list = with(win, cx, |app| if file_view { app.wrapped_list.clone() } else { app.comparison_list.clone() });
        let last = list.item_count() - 1;
        let at_end = || list.bounds_for_item(last).is_some_and(|row| (row.bottom() - list.viewport_bounds().bottom()).abs() < px(1.));
        // Every row is passed at its own height.
        let mut tallest = px(0.);
        for _ in 0..60 {
            let old = list.logical_scroll_top();
            let height = list.bounds_for_item(old.item_ix).unwrap().size.height;
            tallest = tallest.max(height);
            if !file_view {
                // The map counts the lines that are drawn.
                let (lines, line_h) = with(win, cx, |app| {
                    let rows = app.diff_wrapped_rows.borrow();
                    let rows = rows.as_ref().unwrap();
                    (rows.line_at(old.item_ix as f32 + 1.) - rows.line_at(old.item_ix as f32), app.session.preferences.ui_metrics.diff_line_h.round())
                });
                assert!((f32::from(height) / line_h - lines).abs() < 0.05, "{height:?} for {lines} lines");
            }
            wheel(cx, 11.);
            let new = list.logical_scroll_top();
            let moved = if new.item_ix == old.item_ix { new.offset_in_item - old.offset_in_item } else { height - old.offset_in_item + new.offset_in_item };
            assert!(new.item_ix <= old.item_ix + 1 && (moved - px(11.)).abs() < px(0.1), "{old:?} to {new:?}");
        }
        assert!(tallest > px(60.), "the rows wrap: {tallest:?}");
        // The wheel reaches both ends.
        wheel(cx, 1_000_000.);
        assert!(at_end(), "{layout:?} {file_view}");
        wheel(cx, -50.);
        assert!(!at_end());
        wheel(cx, -1_000_000.);
        assert_eq!((list.logical_scroll_top().item_ix, list.logical_scroll_top().offset_in_item), (0, px(0.)));
        // Rows that were never drawn count too after a jump.
        with(win, cx, |app| {
            app.show_selected_file();
            app.file_view = file_view;
        });
        settle(win, cx);
        list.scroll_to(gpui::ListOffset { item_ix: last / 2, offset_in_item: px(0.) });
        settle(win, cx);
        wheel(cx, -1500.);
        let top = list.logical_scroll_top().item_ix;
        assert!(top < last / 2 && top + 120 > last / 2, "{top} of {last}");
        if !file_view {
            drag(win, cx, "diff-overview-ruler", (0., 900.));
            assert!(at_end(), "the ruler reaches the end, minimap {minimap}");
            drag(win, cx, "diff-overview-ruler", (0., -900.));
            assert_eq!(list.logical_scroll_top().item_ix, 0);
            // The lens covers what is on screen, in the middle too.
            drag(win, cx, "diff-overview-ruler", (0., 100.));
            let (top, bottom) = list.visible_rows();
            assert!(top > 1. && !at_end());
            with(win, cx, |app| {
                let rows = app.diff_wrapped_rows.borrow();
                let rows = rows.as_ref().unwrap();
                let screen = f32::from(list.viewport_bounds().size.height) / app.session.preferences.ui_metrics.diff_line_h.round();
                assert!((rows.line_at(bottom) - rows.line_at(top) - screen).abs() < 0.5);
                assert!((crate::workspace::diff::ruler_top(&list, Some(rows), screen) - rows.line_at(top)).abs() < 0.5);
                assert!((rows.row_at(rows.line_at(top)) - top).abs() < 0.01);
            });
        }
    }
}

#[test]
fn sideways_scrolling_follows_the_mouse_and_stops_at_the_end() {
    let repo = started();
    commit_file(&repo.root, "wide.txt", "x\n", "wide");
    repo.write("wide.txt", &format!("{}\n", "wide ".repeat(40)));
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.session.preferences.word_wrap = false;
        app.select_file("wide.txt".into(), false);
    });
    settle(win, cx);
    let left = |cx: &mut TestAppContext| f32::from(bounds(win, cx, "diff-hscroll-thumb").unwrap().origin.x);
    let start = left(cx);
    drag(win, cx, "diff-hscroll-thumb", (40., 0.));
    with(win, cx, |_| {});
    assert!((left(cx) - start - 40.).abs() < 1., "moved {}", left(cx) - start);
    drag(win, cx, "diff-hscroll-thumb", (900., 0.));
    let end = with(win, cx, |app| app.diff_hscroll);
    keys(win, cx, "right right right");
    assert_eq!(with(win, cx, |app| app.diff_hscroll), end, "there is nothing further right");
    keys(win, cx, "left");
    assert_eq!(with(win, cx, |app| app.diff_hscroll), end - 64.);
}

#[test]
fn file_lists_and_the_commit_box_share_the_panel() {
    let repo = started();
    for n in 0..30 {
        repo.write(&format!("staged{n}.txt"), "s\n");
    }
    repo.git(&["add", "."]);
    for n in 0..30 {
        repo.write(&format!("loose{n}.txt"), "l\n");
    }
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let unstaged: fn(&Preferences) -> f32 = |p| p.unstaged_height;
    let commit: fn(&Preferences) -> f32 = |p| p.commit_box_height;
    let handle = "resize-unstaged-staged";
    drag(win, cx, handle, (0., -600.));
    assert_eq!(height(win, cx, unstaged), 64.);
    drag(win, cx, handle, (0., 30.));
    assert_eq!(height(win, cx, unstaged), 94.);
    drag(win, cx, handle, (0., 800.));
    let most = height(win, cx, unstaged);
    let room = with(win, cx, |app| app.working_files_height.get());
    assert!(most > 94. && most <= room - 64., "{most} of {room}");
    // Growing the commit box cannot push the lists out of the panel.
    drag(win, cx, "resize-commit-box", (0., 600.));
    assert_eq!(height(win, cx, commit), 88.);
    drag(win, cx, "resize-commit-box", (0., -20.));
    assert_eq!(height(win, cx, commit), 108.);
    drag(win, cx, "resize-commit-box", (0., -800.));
    with(win, cx, |_| {});
    let room = with(win, cx, |app| app.working_files_height.get());
    assert!(height(win, cx, commit) <= 360. && height(win, cx, unstaged) + 64. <= room + 1., "{room}");
    let bottom = bounds(win, cx, "resize-commit-box").unwrap().origin.y;
    assert!(bounds(win, cx, handle).unwrap().origin.y < bottom);
    // With small lists there is room for the commit box to reach its own limit.
    drag(win, cx, handle, (0., -600.));
    drag(win, cx, "resize-commit-box", (0., -800.));
    assert_eq!(height(win, cx, commit), 360.);
}

#[test]
fn preference_merge_and_sidebar_dividers_stay_in_range() {
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "a.txt", "theirs\n", "theirs");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "a.txt", "ours\n", "ours");
    repo.git(&["tag", "v1"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);

    with(win, cx, |app| app.sidebar_sections.extend(["LOCAL", "REMOTE", "TAGS"]));
    // Dragging between two sections moves height from one to the other.
    let sections = |cx: &mut TestAppContext| {
        with(win, cx, |app| {
            let mut all: Vec<_> = app.sidebar_section_heights.iter().map(|(k, h)| (k.to_string(), *h)).collect();
            all.sort_by(|a, b| a.0.cmp(&b.0));
            all
        })
    };
    drag(win, cx, "sec-resize-0", (0., 20.));
    let after = sections(cx);
    let total: f32 = after.iter().map(|(_, h)| h).sum();
    drag(win, cx, "sec-resize-0", (0., -800.));
    let small = sections(cx);
    assert!(small.iter().all(|(_, h)| *h >= 138.), "{small:?}");
    assert!(small != after);
    assert_eq!(small.len(), 2, "{small:?}");
    assert_eq!(small.iter().map(|(_, h)| h).sum::<f32>(), total);

    assert!(git::run(&repo.root, &["merge", "topic"]).is_err());
    with(win, cx, |app| app.start("Refresh", app.repo.root.clone(), vec![], true));
    settle(win, cx);
    with(win, cx, |app| app.resolve_file("a.txt".into()));
    settle(win, cx);
    let output: fn(&Preferences) -> f32 = |p| p.ui_metrics.merge_output_h;
    drag(win, cx, "resize-merge-output", (0., 800.));
    assert_eq!(height(win, cx, output), 120.);
    drag(win, cx, "resize-merge-output", (0., -30.));
    assert_eq!(height(win, cx, output), 150.);
    drag(win, cx, "resize-merge-output", (0., -880.));
    assert_eq!(height(win, cx, output), 640.);
    with(win, cx, |app| {
        app.merge = None;
        app.settings = true;
    });
    let prefs: fn(&Preferences) -> f32 = |p| p.prefs_sidebar_width;
    drag(win, cx, "resize-prefs-sidebar", (-600., 0.));
    assert_eq!(height(win, cx, prefs), 170.);
    drag(win, cx, "resize-prefs-sidebar", (600., 0.));
    assert_eq!(height(win, cx, prefs), 360.);
}
