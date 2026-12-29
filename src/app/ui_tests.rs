//! Checks what each screen offers, so that the next step is always clear.

use super::merge_tests::{confirm, diverged, resolve, stopped};
use super::mouse_tests::{bounds, click, dialog, with_origin};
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
        let crate::workspace::code_text::FieldLayout::Plain(hint) = &shown.as_ref().unwrap().1 else { panic!() };
        assert_eq!(hint.text(), "Description", "the hint stays until something is typed");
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
    with(win, cx, |app| app.open_ai_result_tab("Commit explanation", &text, None));
    assert!(bounds(win, cx, "ai-result-warning").is_none());
    let warning = "The AI saw only the first part. ".repeat(20);
    with(win, cx, |app| app.open_ai_result_tab("Commit explanation", &text, Some(warning)));
    let (shown, page) = (bounds(win, cx, "ai-result-warning").unwrap(), bounds(win, cx, "ai-result-column").unwrap());
    assert!(shown.bottom() <= page.top() && f32::from(shown.size.height) > 40., "it wraps, above the text");
    with(win, cx, |app| app.open_ai_result_tab("Commit explanation", &text, None));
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

fn below(win: super::window_tests::Win, cx: &mut TestAppContext, ids: &[&str], across: bool) {
    let at: Vec<f32> = ids
        .iter()
        .map(|id| {
            let place = bounds(win, cx, id).unwrap_or_else(|| panic!("{id} is not on screen")).origin;
            f32::from(if across { place.x } else { place.y })
        })
        .collect();
    assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{ids:?} are at {at:?}");
}

#[test]
fn ai_actions_are_in_the_details_and_in_the_menu() {
    let repo = started();
    commit_file(&repo.root, "b.txt", "b\n", "second");
    repo.write("a.txt", "parked\n");
    repo.git(&["stash", "push", "-m", "Parked"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let ref_menu = |cx: &mut TestAppContext, kind, value: &str| {
        with(win, cx, |app| app.ref_menu = Some(RefContextMenu { kind, value: value.into(), x: 300., y: 60. }));
        with(win, cx, |_| {});
    };

    with(win, cx, |app| app.select_commit(0));
    with(win, cx, |_| {});
    below(win, cx, &["explain-commit-ai", "review-commit-ai", "recompose-commit-ai"], true);
    for item in ["explain", "review", "recompose"] {
        with(win, cx, |app| {
            app.settings = false;
            app.working_tree();
            app.commit_menu = Some(CommitContextMenu { commit_index: 0, x: 300., y: 60., reset_submenu: false });
        });
        with(win, cx, |_| {});
        below(win, cx, &["ctx-explain-commit", "ctx-review-commit", "ctx-recompose-commit", "ctx-checkout", "ctx-drop"], false);
        // AI is off, so every one of them leads to its settings.
        click(win, cx, &format!("ctx-{item}-commit"));
        with(win, cx, |app| assert!(app.settings && app.prefs_section == "AI" && app.commit_menu.is_none(), "{item}"));
    }

    with(win, cx, |app| {
        app.settings = false;
        app.select_stash("stash@{0}");
    });
    with(win, cx, |_| {});
    assert!(bounds(win, cx, "explain-stash-ai").is_some());
    with(win, cx, |app| app.working_tree());
    ref_menu(cx, "Stash actions", "stash@{0}");
    click(win, cx, "menu:Explain stash");
    with(win, cx, |app| {
        assert!(app.settings && app.selected_stash.is_some());
        app.settings = false;
        app.working_tree();
    });

    // Staged changes can be reviewed and composed; without any, the items would do nothing.
    ref_menu(cx, "WIP actions", "Working Directory");
    assert!(bounds(win, cx, "menu:Stage all changes").is_some() && bounds(win, cx, "menu:Review staged changes").is_none());
    let commands = |cx: &mut TestAppContext| {
        with(win, cx, |app| {
            app.palette_query = "✦".into();
            let names = app.palette_items().into_iter().filter_map(|entry| match entry {
                // A question can always be asked.
                crate::panels::PaletteEntry::Ai(name, _) => Some(name).filter(|name| !name.contains("Ask About")),
                _ => None,
            });
            let names: Vec<_> = names.collect();
            app.palette_query.clear();
            names
        })
    };
    assert!(commands(cx).is_empty());
    repo.write("a.txt", "staged\n");
    repo.git(&["add", "."]);
    with(win, cx, |app| app.start("Refresh", app.repo.root.clone(), vec![], true));
    super::window_tests::settle(win, cx);
    ref_menu(cx, "WIP actions", "Working Directory");
    below(win, cx, &["menu:Review staged changes", "menu:Compose commits", "menu:Stage all changes", "menu:Discard all changes"], false);
    with(win, cx, |app| app.ref_menu = None);
    with(win, cx, |_| {});
    assert!(bounds(win, cx, "review-staged").is_some() && bounds(win, cx, "compose-commits-ai").is_some());
    assert_eq!(commands(cx), ["✦ Review Staged Changes", "✦ Compose Commits from Staged Changes"]);
    with(win, cx, |app| app.select_commit(0));
    assert_eq!(commands(cx).len(), 5);
}

#[test]
fn menus_opened_at_an_edge_stay_inside_the_window() {
    let repo = started();
    commit_file(&repo.root, "b.txt", "b\n", "second");
    repo.git(&["branch", "topic"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    for (width, height) in [(1400., 900.), (1000., 650.)] {
        gpui::VisualTestContext::from_window(win.into(), cx).simulate_resize(gpui::size(px(width), px(height)));
        for menu in ["commit-ctx-popup", "ref-ctx-popup", "file-ctx-popup"] {
            with(win, cx, |app| {
                let (x, y) = (width - 5., height - 5.);
                app.commit_menu = None;
                app.ref_menu = None;
                app.file_menu = None;
                match menu {
                    "commit-ctx-popup" => app.commit_menu = Some(CommitContextMenu { commit_index: 0, x, y, reset_submenu: true }),
                    "ref-ctx-popup" => app.ref_menu = Some(RefContextMenu { kind: "Branch actions", value: "topic".into(), x, y }),
                    _ => app.file_menu = Some(FileContextMenu { path: "a.txt".into(), staged: true, untracked: false, commit_sha: None, x, y }),
                }
            });
            with(win, cx, |_| {});
            let card = bounds(win, cx, menu).unwrap();
            assert!(
                f32::from(card.top()) >= 47. && f32::from(card.bottom()) <= height - 7. && f32::from(card.right()) <= width - 7.,
                "{menu} at {width}x{height}: {card:?}"
            );
            // Nothing is squashed to make it fit.
            let item = match menu {
                "commit-ctx-popup" => "ctx-checkout",
                "ref-ctx-popup" => "menu:Checkout branch",
                _ => "fctx-diff",
            };
            assert_eq!(f32::from(bounds(win, cx, item).unwrap().size.height), 26., "{item}");
        }
    }
}

#[test]
fn merging_a_remote_branch_asks_first() {
    let (repo, _bare) = with_origin();
    let (start, topic) = (repo.git(&["rev-parse", "main"]), repo.git(&["rev-parse", "origin/topic"]));
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let choose = |cx: &mut TestAppContext| {
        with(win, cx, |app| {
            app.ref_menu = Some(RefContextMenu { kind: "Remote branch actions", value: "origin/topic".into(), x: 300., y: 60. });
        });
        with(win, cx, |_| {});
        click(win, cx, "menu:Merge remote branch");
        super::window_tests::settle(win, cx);
    };
    choose(cx);
    let (kind, value, _) = dialog(win, cx);
    assert_eq!((&*kind, &*value), ("Merge branch", "origin/topic"));
    keys(win, cx, "escape");
    super::window_tests::settle(win, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), start, "nothing is merged without a yes");

    choose(cx);
    with(win, cx, |app| app.dialog.as_mut().unwrap().merge_mode = 1);
    click(win, cx, "confirm");
    super::window_tests::settle(win, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD^2"]), topic);
    assert_eq!(repo.git(&["show", "-s", "--format=%s"]), "Merge remote-tracking branch 'origin/topic'");

    // A local branch with the same name must not be merged in its place.
    repo.git(&["reset", "--hard", &start]);
    repo.git(&["branch", "origin/topic", "main"]);
    with(win, cx, |app| app.start("Refresh", app.repo.root.clone(), vec![], true));
    super::window_tests::settle(win, cx);
    choose(cx);
    assert_eq!(dialog(win, cx).1, "refs/remotes/origin/topic");
    click(win, cx, "confirm");
    super::window_tests::settle(win, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), topic);
}

/// Build output that is not ignored yet.
#[test]
fn the_discard_preview_is_quick_with_many_new_files() {
    let repo = started();
    for folder in 0..20 {
        std::fs::create_dir_all(repo.dir.path().join(format!("out/{folder}"))).unwrap();
        repo.write(&format!("out/{folder}/first"), "");
        for file in 0..1_000 {
            std::fs::write(repo.dir.path().join(format!("out/{folder}/{file}.txt")), "").unwrap();
        }
    }
    repo.git(&["add", "out/0/first", "out/1/first", "out/2/first", "out/3/first", "out/4/first", "out/5/first"]);
    std::fs::create_dir(repo.dir.path().join("empty")).unwrap();
    let start = std::time::Instant::now();
    let text = git::impact(&repo.root, "Discard all changes", "").unwrap().unwrap();
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    assert!(text.ends_with("\nWould remove empty/"), "only the empty folder is extra: {}", &text[text.len().saturating_sub(200)..]);
}

fn resize(win: super::window_tests::Win, cx: &mut TestAppContext, width: f32, height: f32) {
    gpui::VisualTestContext::from_window(win.into(), cx).simulate_resize(gpui::size(px(width), px(height)));
    with(win, cx, |_| {});
}

#[test]
fn many_tabs_scroll_and_leave_room_for_the_buttons() {
    let repos: Vec<_> = (0..12).map(|_| started()).collect();
    let roots: Vec<&str> = repos.iter().map(|repo| repo.root.as_str()).collect();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &roots);
    resize(win, cx, 1000., 650.);
    let plus = bounds(win, cx, "open-plus").unwrap();
    let gear = bounds(win, cx, "preferences").unwrap();
    assert!(plus.right() < gear.left() && gear.right() <= px(1000.), "{plus:?} {gear:?}");

    // The tab in use is brought into view, but scrolling away from it is allowed.
    let visible = |cx: &mut TestAppContext, tab: &str| {
        with(win, cx, |_| {});
        let tab = bounds(win, cx, tab).unwrap();
        tab.left() >= px(0.) && tab.right() <= plus.left() + px(1.)
    };
    assert!(visible(cx, "tab-0") && !visible(cx, "tab-11"));
    with(win, cx, |app| app.open(roots[11].into()));
    super::window_tests::settle(win, cx);
    assert!(visible(cx, "tab-11") && !visible(cx, "tab-0"));
    with(win, cx, |app| app.tab_scroll.set_offset(gpui::point(px(0.), px(0.))));
    assert!(visible(cx, "tab-0") && !visible(cx, "tab-11"));

    // Tabs are measured where they are drawn, which dropping one relies on.
    with(win, cx, |app| app.tab_scroll.scroll_to_item(11));
    with(win, cx, |_| {});
    let drawn = bounds(win, cx, "tab-11").unwrap().center().x;
    with(win, cx, |app| assert_eq!(app.tab_midpoints.borrow()[11].1, drawn));
    click(win, cx, "tab-10");
    with(win, cx, |app| assert_eq!(app.repo.root, roots[10]));
}

#[test]
fn dialog_buttons_stay_in_the_window_at_every_zoom() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    resize(win, cx, 1000., 650.);
    for zoom in [100, 150, 200] {
        for kind in ["Add worktree", "Clone repository", "Create branch"] {
            with(win, cx, |app| {
                app.session.preferences.zoom_percent = zoom;
                app.dialog(kind, "");
            });
            with(win, cx, |_| {});
            let buttons = bounds(win, cx, "dialog-buttons").unwrap_or_else(|| panic!("{kind}"));
            assert!(buttons.top() >= px(0.) && buttons.bottom() <= px(650.), "{kind} at {zoom}%: {buttons:?}");
        }
    }
}

#[test]
fn bars_and_tabs_grow_with_the_zoom() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let height = |cx: &mut TestAppContext, zoom: u16| {
        with(win, cx, |app| app.session.preferences.zoom_percent = zoom);
        with(win, cx, |_| {});
        f32::from(bounds(win, cx, "tab-0").unwrap().size.height)
    };
    assert_eq!((height(cx, 100), height(cx, 200), height(cx, 80)), (32., 64., 32.));
    // A menu opens below the toolbar.
    for zoom in [100, 200] {
        with(win, cx, |app| {
            app.session.preferences.zoom_percent = zoom;
            app.branch_menu_open = true;
        });
        with(win, cx, |_| {});
        let menu = bounds(win, cx, "branch-popover").unwrap();
        let toolbar = bounds(win, cx, "toolbar-Branch").unwrap();
        assert!(menu.top() >= toolbar.bottom(), "{zoom}%: {menu:?} {toolbar:?}");
    }
}

#[test]
fn long_branch_names_leave_room_for_the_count_of_the_others() {
    let repo = started();
    for name in ["one", "two", "three", "four"] {
        repo.git(&["branch", &format!("feature/a-really-long-branch-name-that-cannot-fit-{name}")]);
    }
    // The current branch would be shown first.
    commit_file(&repo.root, "b.txt", "b\n", "second");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |_| {});
    let row = (0..5).find(|row| bounds(win, cx, &format!("more-refs-{row}")).is_some()).expect("a count");
    let [cell, pill, more] = ["ref-cell", "ref-pill", "more-refs"].map(|part| bounds(win, cx, &format!("{part}-{row}")).unwrap());
    assert!(pill.right() <= more.left() && more.right() <= cell.right(), "{cell:?} {pill:?} {more:?}");
}

#[test]
fn binary_files_have_no_buttons_for_text() {
    let repo = started();
    std::fs::write(repo.dir.path().join("data.bin"), [0u8, 159, 146, 150, 0]).unwrap();
    repo.write("a.txt", "changed\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    for (file, shown) in [("a.txt", true), ("data.bin", false)] {
        with(win, cx, |app| app.select_file(file.into(), false));
        with(win, cx, |_| {});
        for button in ["blame-toggle", "Split", "minimap-toggle"] {
            assert_eq!(bounds(win, cx, button).is_some(), shown, "{button} for {file}");
        }
        assert!(bounds(win, cx, "close-file").is_some());
    }
}

#[test]
fn a_reference_is_described_in_words() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        let commit = app.repo.commits[0].clone();
        let short = &commit.id[..7];
        assert_eq!(app.commit_words(&commit.id), format!("commit {short} “{}”", commit.subject));
        assert_eq!(app.commit_words(&"f".repeat(40)), "commit fffffff");
        for (name, shown) in [("topic/a", "topic/a"), ("refs/heads/topic", "topic"), ("refs/remotes/origin/a", "origin/a")] {
            assert_eq!(app.commit_words(name), shown);
        }
    });
}

#[test]
fn launchpad_cards_keep_their_text_and_buttons_apart() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let mr: gitlab::GitLabMergeRequest = serde_json::from_str(
        r#"{"iid":5,"project_id":7,"title":"A title that is long enough to need a lot of room in a card","state":"opened","source_branch":"search","target_branch":"main"}"#,
    )
    .unwrap();
    let key = mr.launchpad_key();
    with(win, cx, |app| {
        app.session.preferences.gitlab.enabled = true;
        app.launchpad_data = Some(gitlab::GitLabLaunchpadData { merge_requests: vec![mr], ..Default::default() });
        app.tab = "Launchpad".into();
    });
    for (width, height, zoom) in [(1400., 900., 100), (1000., 650., 100), (1000., 650., 200)] {
        with(win, cx, |app| app.session.preferences.zoom_percent = zoom);
        resize(win, cx, width, height);
        let text = bounds(win, cx, "lp-card-text").unwrap();
        let first = bounds(win, cx, &format!("lp-clone:{key}")).unwrap();
        let last = bounds(win, cx, &format!("lp-snooze:{key}")).unwrap();
        assert!(f32::from(text.size.width) >= 299., "{text:?}");
        assert!(text.right() <= first.left() || text.bottom() <= first.top(), "{width} at {zoom}%: {text:?} {first:?}");
        assert!(last.right() <= px(width), "{last:?}");
    }
}

/// The part of a row's text that says what it is, and the controls beside it, are all inside the window.
fn inside(win: super::window_tests::Win, cx: &mut TestAppContext, ids: &[&str], width: f32, height: f32) {
    for id in ids {
        let found = bounds(win, cx, id).unwrap_or_else(|| panic!("{id} is not drawn"));
        assert!(
            found.left() >= px(0.) && found.top() >= px(0.) && found.right() <= px(width) && found.bottom() <= px(height),
            "{id}: {found:?}"
        );
    }
}

#[test]
fn bars_keep_every_button_in_a_small_or_zoomed_window() {
    let repo = started();
    let path = "a-folder/with-a-really-long-name-that-goes-on/and-a-file-with-a-long-name-too.txt";
    std::fs::create_dir_all(repo.dir.path().join(path).parent().unwrap()).unwrap();
    commit_file(&repo.root, path, "one\n", "add");
    repo.write(path, "two\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    for (width, height, zoom) in [(1000., 650., 100), (1470., 900., 200)] {
        with(win, cx, |app| app.session.preferences.zoom_percent = zoom);
        resize(win, cx, width, height);
        with(win, cx, |app| {
            app.file_editor = None;
            app.open_file_editor(path.into());
        });
        with(win, cx, |_| {});
        inside(win, cx, &["file-title", "copy-file-path", "close-file"], width, height);
        let [title, copy, close, panel] = ["file-title", "copy-file-path", "close-file", "toggle-ignored-files"].map(|id| bounds(win, cx, id).unwrap());
        assert!(f32::from(title.size.width) >= 129., "{title:?}");
        assert!(title.right() <= copy.left() || title.bottom() <= copy.top(), "{title:?} {copy:?}");
        assert!(copy.right() <= close.left() && close.right() < panel.left(), "{copy:?} {close:?}");

        with(win, cx, |app| {
            app.file.clear();
            app.file_editor = None;
            app.open_git_console();
        });
        with(win, cx, |_| {});
        inside(win, cx, &["term-clear", "term-close"], width, height);
        let [close, panel] = ["term-close", "toggle-ignored-files"].map(|id| bounds(win, cx, id).unwrap());
        assert!(close.right() < panel.left(), "{zoom}%: {close:?} {panel:?}");
        inside(win, cx, &["toggle-ignored-files"], width, height);

        with(win, cx, |app| {
            app.terminal_open = false;
            app.select_commit(0);
        });
        with(win, cx, |_| {});
        inside(win, cx, &["work-changes", "copy-id", "copy-msg", "commit-actions", "commit-files"], width, height);
        let files = bounds(win, cx, "commit-files").unwrap();
        assert!(f32::from(files.size.height) >= 92., "{files:?}");
        with(win, cx, |app| app.working_tree());
    }
}

#[test]
fn a_question_below_the_toolbar_keeps_its_buttons_with_a_long_branch_name() {
    let (repo, _origin) = with_origin();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    resize(win, cx, 1000., 650.);
    with(win, cx, |app| {
        app.toolbar_prompt = Some(ToolbarPrompt::SetUpstream {
            local_branch: "feature/a-really-long-branch-name-that-says-everything-about-it".into(),
            remote: "origin".into(),
            remote_dropdown_open: false,
            intent: UpstreamPromptIntent::Push,
            error: Some("Enter a branch name".into()),
        });
    });
    with(win, cx, |_| {});
    inside(win, cx, &["upstream-remote-select", "upstream-prompt-submit", "upstream-prompt-cancel"], 1000., 650.);
}

#[test]
fn the_rebase_window_holds_its_buttons_at_every_zoom() {
    let repo = started();
    let base = repo.git(&["rev-parse", "HEAD"]);
    for n in 0..12 {
        commit_file(&repo.root, "b.txt", &format!("{n}\n"), &format!("commit {n}"));
    }
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    resize(win, cx, 1000., 650.);
    with(win, cx, |app| app.open_interactive_rebase(&base));
    super::window_tests::settle(win, cx);
    for zoom in [100, 150, 200] {
        with(win, cx, |app| app.session.preferences.zoom_percent = zoom);
        with(win, cx, |_| {});
        with(win, cx, |_| {});
        inside(win, cx, &["modal-card", "close-irebase", "run-irebase", "cancel-irebase"], 1000., 650.);
        let window = bounds(win, cx, "modal-card").unwrap();
        for id in ["close-irebase", "run-irebase", "cancel-irebase"] {
            let button = bounds(win, cx, id).unwrap();
            assert!(button.bottom() <= window.bottom() && button.right() <= window.right(), "{id} at {zoom}%: {button:?} {window:?}");
        }
    }
}

#[test]
fn a_checkout_without_a_branch_is_marked_in_the_graph() {
    let repo = started();
    commit_file(&repo.root, "b.txt", "b\n", "second");
    commit_file(&repo.root, "b.txt", "c\n", "third");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    assert!(bounds(win, cx, "detached-head").is_none());
    repo.git(&["switch", "-q", "--detach", "HEAD~1"]);
    with(win, cx, |app| app.refresh_workspace());
    super::window_tests::settle(win, cx);
    let mark = bounds(win, cx, "detached-head").unwrap();
    let row = bounds(win, cx, "ref-cell-1").unwrap();
    assert!(mark.top() >= row.top() && mark.bottom() <= row.bottom(), "{mark:?} {row:?}");
}

#[test]
fn code_is_the_same_size_in_every_view() {
    let repo = started();
    repo.write("a.txt", "changed\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let width = |cx: &mut TestAppContext, zoom: u16| {
        with(win, cx, |app| {
            app.session.preferences.zoom_percent = zoom;
            app.select_file("a.txt".into(), false);
            app.show_selected_file();
        });
        super::window_tests::settle(win, cx);
        f32::from(bounds(win, cx, "code-line-0").unwrap().size.height)
    };
    let (normal, double) = (width(cx, 100), width(cx, 200));
    assert!((double / normal - 2.).abs() < 0.1, "{normal} {double}");
}

#[test]
fn sidebar_headings_show_their_names_when_there_is_room() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let name = bounds(win, cx, "section-name-WORKTREES").unwrap();
    assert!(f32::from(name.size.width) > 80., "{name:?}");
    with(win, cx, |app| app.session.preferences.zoom_percent = 200);
    with(win, cx, |_| {});
    let [plus, name] = ["add-ref-5", "section-name-WORKTREES"].map(|id| bounds(win, cx, id).unwrap());
    let sidebar = bounds(win, cx, "refs").unwrap();
    assert!(name.right() <= plus.left() && plus.right() <= sidebar.right(), "{name:?} {plus:?} {sidebar:?}");
}

#[test]
fn every_popup_fits_in_a_low_window_and_can_be_scrolled() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    resize(win, cx, 1000., 500.);
    with(win, cx, |app| app.session.preferences.zoom_percent = 200);
    type Open = fn(&mut App);
    let popups: [(&str, Open); 7] = [
        ("shortcuts", |app| app.shortcuts_open = true),
        ("actions", |app| app.actions_open = true),
        ("gitflow", |app| app.gitflow_open = true),
        ("lfs", |app| app.lfs_open = true),
        ("bisect", |app| app.bisect_open = true),
        ("search", |app| app.grep_open = true),
        ("cleanup", App::open_branch_cleanup),
    ];
    for (name, show) in popups {
        with(win, cx, show);
        super::window_tests::settle(win, cx);
        inside(win, cx, &["modal-card"], 1000., 500.);
        keys(win, cx, "escape");
        assert!(bounds(win, cx, "modal-card").is_none(), "{name} is still open");
    }
    // The last button of a long one can be reached.
    with(win, cx, |app| app.lfs_open = true);
    with(win, cx, |_| {});
    let last = |cx: &mut TestAppContext| (0..20).filter_map(|n| bounds(win, cx, &format!("lfs-cmd-{n}"))).last().unwrap();
    assert!(last(cx).bottom() > px(500.), "{:?}", last(cx));
    let mut window = gpui::VisualTestContext::from_window(win.into(), cx);
    window.simulate_event(gpui::ScrollWheelEvent {
        position: gpui::point(px(500.), px(250.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-2000.))),
        ..Default::default()
    });
    with(win, cx, |_| {});
    let card = bounds(win, cx, "modal-card").unwrap();
    assert!(last(cx).bottom() <= card.bottom(), "{:?} {card:?}", last(cx));
}

#[test]
fn the_name_of_a_setting_is_level_with_its_first_control() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    resize(win, cx, 1470., 2400.);
    with(win, cx, App::open_preferences);
    for zoom in [100, 200] {
        for (section, name, control) in [
            ("General", "Ask Before", "confirm-operation-0"),
            ("General", "Automatic Fetch", "pref-auto-fetch-0"),
            ("General", "Default Branch Name", "save-default-branch"),
            ("General", "Initial Commits in Graph", "apply-initial-commits"),
            ("UI Customization", "Default Pull Action", "pref-pull-0"),
        ] {
            with(win, cx, |app| {
                app.session.preferences.zoom_percent = zoom;
                app.prefs_section = section;
            });
            let name_at = bounds(win, cx, &format!("setting-{name}")).unwrap();
            let control_at = bounds(win, cx, control).unwrap();
            let apart = |a: gpui::Pixels, b: gpui::Pixels| (f32::from(a) - f32::from(b)).abs();
            assert!(apart(name_at.top(), control_at.top()) < 2., "{name} at {zoom}%: {name_at:?} and {control_at:?}");
            // A long name takes a second line when zoomed.
            if zoom == 100 {
                assert!(apart(name_at.center().y, control_at.center().y) < 2., "{name}: {name_at:?} and {control_at:?}");
            }
        }
    }
}
