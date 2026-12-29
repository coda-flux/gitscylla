//! Drives real workspace windows off screen: keyboard input, moving tabs, and drawing every screen.
//! Each test has its own settings file and clipboard.

use super::{mouse_tests::click, state_tests::Fixture};
use crate::*;
use git::ops_tests::commit_file;
use gpui::{TestAppContext, WindowHandle};

pub(super) type Win = WindowHandle<App>;

pub(super) fn open(cx: &mut TestAppContext, tabs: &[&str]) -> Win {
    open_with_height(cx, tabs, 900.)
}

/// Changing the size of a test window later has no effect.
fn open_with_height(cx: &mut TestAppContext, tabs: &[&str], height: f32) -> Win {
    let session = Session {
        active: tabs.first().unwrap_or(&"").to_string(),
        open_tabs: tabs.iter().map(|tab| tab.to_string()).collect(),
        ..Session::default()
    };
    let bounds = WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(height))));
    let win = cx.update(|cx| open_workspace_window(cx, session, bounds, true, None, None, false)).unwrap();
    settle(win, cx);
    win
}

/// Lets the window's own timer poll until nothing is running. Every change is also drawn.
pub(super) fn settle(win: Win, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        cx.background_executor.advance_clock(Duration::from_millis(45));
        cx.run_until_parked();
        if !with(win, cx, |app| app.task.is_some() || app.fetch.is_some()) {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "task did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(super) fn with<R>(win: Win, cx: &mut TestAppContext, run: impl FnOnce(&mut App) -> R) -> R {
    win.update(cx, |app, _, cx| {
        let result = run(app);
        cx.notify();
        result
    })
    .unwrap()
}

pub(super) fn keys(win: Win, cx: &mut TestAppContext, keys: &str) {
    cx.simulate_keystrokes(win.into(), keys);
}

pub(super) fn type_text(win: Win, cx: &mut TestAppContext, text: &str) {
    for ch in text.chars() {
        let key = if ch == ' ' { "space".into() } else { ch.to_string() };
        let stroke = gpui::Keystroke { key, key_char: Some(ch.to_string()), modifiers: gpui::Modifiers::default() };
        cx.dispatch_keystroke(win.into(), stroke);
    }
    cx.run_until_parked();
}

pub(super) fn is_open(win: Win, cx: &mut TestAppContext) -> bool {
    cx.windows().contains(&win.into())
}

pub(super) fn started() -> Fixture {
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo
}

#[test]
fn a_commit_can_be_written_with_the_keyboard() {
    let repo = started();
    repo.write("a.txt", "two\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    keys(win, cx, "ctrl-shift-s");
    settle(win, cx);
    keys(win, cx, "ctrl-shift-m");
    type_text(win, cx, "Add café 🎉");
    keys(win, cx, "enter");
    type_text(win, cx, "First line");
    keys(win, cx, "enter");
    type_text(win, cx, "Second");
    keys(win, cx, "shift-tab");
    with(win, cx, |app| assert!(app.editing == Some(Field::Summary)));
    keys(win, cx, "backspace backspace tab ctrl-enter");
    settle(win, cx);
    with(win, cx, |app| {
        assert!(!app.error, "{}", app.notice);
        assert!(app.summary.is_empty() && app.description.is_empty());
    });
    assert_eq!(repo.git(&["show", "-s", "--format=%B"]), "Add café\n\nFirst line\nSecond");

    keys(win, cx, "escape ctrl-z");
    settle(win, cx);
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]), "1");
    keys(win, cx, "ctrl-shift-z");
    settle(win, cx);
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]), "2");
}

#[test]
fn text_editing_keys_respect_words_lines_and_characters() {
    let repo = started();
    repo.write("a.txt", "  héllo wörld\nsecond 🎉 line\n\nlast\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.open_file_editor("a.txt".into()));
    let place = |win: Win, cx: &mut TestAppContext, cursor: usize| {
        with(win, cx, |app| {
            app.editing = Some(Field::FileEditor);
            (app.cursor, app.selection_anchor) = (cursor, cursor);
        });
    };
    let text = |win: Win, cx: &mut TestAppContext| with(win, cx, |app| app.file_editor.as_ref().unwrap().text.clone());
    let original = text(win, cx);

    // Each case starts from the same text: position, keys, and the expected text.
    let cases = [
        (15, "backspace", "  héllo wörl\nsecond 🎉 line\n\nlast\n"),
        (15, "alt-backspace", "  héllo \nsecond 🎉 line\n\nlast\n"),
        (15, "ctrl-backspace", "\nsecond 🎉 line\n\nlast\n"),
        (0, "alt-delete", " wörld\nsecond 🎉 line\n\nlast\n"),
        (2, "ctrl-delete", "  \nsecond 🎉 line\n\nlast\n"),
        (15, "home backspace", " héllo wörld\nsecond 🎉 line\n\nlast\n"),
        (15, "shift-tab", "héllo wörld\nsecond 🎉 line\n\nlast\n"),
        (15, "enter x", "  héllo wörld\n  x\nsecond 🎉 line\n\nlast\n"),
        (23, "right right left left delete", "  héllo wörld\nsecond  line\n\nlast\n"),
        (0, "shift-down x", "xsecond 🎉 line\n\nlast\n"),
        (0, "end tab", "  héllo wörld    \nsecond 🎉 line\n\nlast\n"),
        (0, "alt-down x", "  héllo wörld\nsecond 🎉 line\nx\nlast\n"),
        (0, "ctrl-a x", "x"),
        (0, "ctrl-end x", "  héllo wörld\nsecond 🎉 line\n\nlast\nx"),
        (2, "alt-shift-right ctrl-x ctrl-end ctrl-v", "   wörld\nsecond 🎉 line\n\nlast\nhéllo"),
        (2, "alt-shift-right ctrl-c right ctrl-v", "  héllohéllo wörld\nsecond 🎉 line\n\nlast\n"),
        (36, "alt-up x", "  héllo wörld\nsecond 🎉 line\nx\nlast\n"),
        (0, "pagedown x", "  héllo wörld\nsecond 🎉 line\n\nlast\nx"),
    ];
    for (cursor, strokes, expected) in cases {
        place(win, cx, cursor);
        keys(win, cx, strokes);
        assert_eq!(text(win, cx), expected, "{strokes}");
        for _ in 0..4 {
            keys(win, cx, "ctrl-z");
        }
        assert_eq!(text(win, cx), original, "undo after {strokes}");
        with(win, cx, |app| assert!(!app.file_editor.as_ref().unwrap().dirty));
    }
    place(win, cx, 0);
    keys(win, cx, "x ctrl-z ctrl-shift-z");
    assert!(text(win, cx).starts_with("x  h"));
    keys(win, cx, "ctrl-z ctrl-y ctrl-s");
    settle(win, cx);
    assert!(repo.read("a.txt").starts_with("x  h"));

    // Moving down through a short line keeps the column.
    place(win, cx, 0);
    keys(win, cx, "ctrl-a backspace");
    type_text(win, cx, "abcdef");
    keys(win, cx, "enter enter");
    type_text(win, cx, "uvwxyz");
    keys(win, cx, "left left up up x");
    assert!(text(win, cx).starts_with("abcdxef"), "{}", text(win, cx));
}

#[test]
fn searching_and_moving_through_history_with_the_keyboard() {
    let repo = started();
    for (text, subject) in [("one\ntwo\n", "Fix login"), ("one\ntwo\nthree\n", "Other"), ("four\n", "Fix logout")] {
        commit_file(&repo.root, "a.txt", text, subject);
    }
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let subject = |win: Win, cx: &mut TestAppContext| {
        with(win, cx, |app| app.selected.map(|index| app.repo.commits[index].subject.clone()))
    };
    keys(win, cx, "down down");
    assert_eq!(subject(win, cx).as_deref(), Some("Other"));
    keys(win, cx, "up up up");
    assert_eq!(subject(win, cx), None, "going up from the newest commit shows the working tree");

    keys(win, cx, "ctrl-f");
    type_text(win, cx, "fix");
    keys(win, cx, "enter enter");
    assert_eq!(subject(win, cx).as_deref(), Some("Fix login"));
    keys(win, cx, "escape");
    with(win, cx, |app| assert!(!app.commit_search_open && app.commit_search.is_empty()));

    keys(win, cx, "enter");
    with(win, cx, |app| assert!(app.file == "a.txt" && app.diff.contains("+two")));
    keys(win, cx, "ctrl-f");
    type_text(win, cx, "two");
    keys(win, cx, "enter alt-down right");
    with(win, cx, |app| assert!(app.diff_search_match.is_some()));
    keys(win, cx, "escape alt-down alt-up right");
    with(win, cx, |app| {
        assert!(!app.diff_search_open && app.comparison_hunk == Some(0));
        assert_eq!(app.diff_hscroll, 0., "short lines have nowhere to go");
    });
    // Escape goes back one step at a time.
    keys(win, cx, "escape");
    with(win, cx, |app| assert!(app.file.is_empty() && app.selected.is_some()));

    keys(win, cx, "ctrl-shift-f");
    type_text(win, cx, "four");
    keys(win, cx, "enter");
    with(win, cx, |app| {
        assert!(app.grep_open);
        assert_eq!(app.grep_results, [("a.txt".to_string(), 1, "four".to_string())]);
    });
    keys(win, cx, "escape");
    with(win, cx, |app| assert!(!app.grep_open));
}

#[test]
fn shortcuts_stay_out_of_open_dialogs() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    keys(win, cx, "ctrl-b");
    type_text(win, cx, "topic");
    // None of these may act behind the dialog.
    keys(win, cx, "ctrl-w ctrl-l ctrl-j ctrl-p ctrl-t");
    with(win, cx, |app| {
        assert_eq!(app.dialog.as_ref().unwrap().value, "topic");
        assert!(app.task.is_none() && !app.palette_open && !app.sidebar_collapsed);
        assert_eq!((app.tab.as_str(), app.session.open_tabs.len()), ("Graph", 1));
    });
    keys(win, cx, "enter");
    settle(win, cx);
    assert_eq!(repo.git(&["branch", "--show-current"]), "topic");
    with(win, cx, |app| assert!(app.dialog.is_none(), "{}", app.notice));

    // A form with two required fields moves on instead of confirming half of it.
    with(win, cx, |app| app.dialog("Add remote", ""));
    with(win, cx, |app| app.editing = Some(Field::Value));
    type_text(win, cx, "origin");
    keys(win, cx, "enter");
    with(win, cx, |app| assert!(app.editing == Some(Field::Extra)));
    assert!(repo.git(&["remote"]).is_empty());
    type_text(win, cx, "/tmp/somewhere");
    keys(win, cx, "tab shift-tab enter");
    settle(win, cx);
    assert_eq!(repo.git(&["remote", "get-url", "origin"]), "/tmp/somewhere");

    // An empty name is not accepted, and Escape cancels.
    keys(win, cx, "ctrl-b enter");
    with(win, cx, |app| assert!(app.dialog.is_some()));
    keys(win, cx, "escape");
    with(win, cx, |app| assert!(app.dialog.is_none()));
}

#[test]
fn enter_never_discards_an_unsaved_draft() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.open_file_editor("a.txt".into());
        app.editing = Some(Field::FileEditor);
        app.cursor = 0;
        app.selection_anchor = 0;
    });
    keys(win, cx, "x ctrl-w");
    with(win, cx, |app| assert_eq!(app.dialog.as_ref().unwrap().kind, "Discard unsaved edits"));
    keys(win, cx, "enter");
    with(win, cx, |app| assert!(app.file_editor.as_ref().unwrap().dirty));
    keys(win, cx, "escape");
    with(win, cx, |app| {
        assert!(app.dialog.is_none());
        assert_eq!(app.file_editor.as_ref().unwrap().text, "xone\n");
    });
    // The window's close button asks as well.
    assert!(!close_button(win, cx));
    with(win, cx, |app| assert!(app.dialog.is_some()));
    assert_eq!(repo.read("a.txt"), "one\n");
}

fn close_button(win: Win, cx: &mut TestAppContext) -> bool {
    gpui::VisualTestContext::from_window(win.into(), cx).simulate_close()
}

#[test]
fn the_command_palette_runs_what_was_typed() {
    let repo = started();
    repo.git(&["branch", "feature/search"]);
    repo.git(&["tag", "v1"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let run = |win: Win, cx: &mut TestAppContext, query: &str| {
        keys(win, cx, "ctrl-p");
        type_text(win, cx, query);
        with(win, cx, |app| assert!(!app.palette_items().is_empty(), "nothing found for {query}"));
        keys(win, cx, "enter");
        settle(win, cx);
        with(win, cx, |app| assert!(!app.palette_open));
    };
    run(win, cx, "view reflog");
    with(win, cx, |app| assert!(app.reflog_entries.is_some()));
    keys(win, cx, "escape");
    run(win, cx, "feature/search");
    assert_eq!(repo.git(&["branch", "--show-current"]), "feature/search");
    keys(win, cx, "ctrl-p up down down up escape");
    with(win, cx, |app| assert!(!app.palette_open && app.palette_query.is_empty()));
    keys(win, cx, "ctrl-p");
    type_text(win, cx, "no such thing at all");
    keys(win, cx, "down enter ctrl-p");
    settle(win, cx);
    with(win, cx, |app| assert!(!app.palette_open && app.dialog.is_none()));

    win.update(cx, |app, _, cx| {
        app.run_palette_entry(crate::panels::PaletteEntry::Tag("v1".into()), cx);
        assert_eq!(app.selected, Some(0));
        app.run_palette_entry(crate::panels::PaletteEntry::Tag("missing".into()), cx);
        assert!(app.notice.contains("outside the currently loaded commits"));
    })
    .unwrap();
}

#[test]
fn repository_tabs_switch_close_and_reopen() {
    let repos = [started(), started(), started()];
    let roots: Vec<&str> = repos.iter().map(|repo| repo.root.as_str()).collect();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &roots);
    let step = |win: Win, cx: &mut TestAppContext, strokes: &str| {
        keys(win, cx, strokes);
        settle(win, cx);
        with(win, cx, |app| {
            assert!(!app.error, "{}", app.notice);
            roots.iter().position(|root| *root == app.repo.root)
        })
    };
    assert_eq!(step(win, cx, "ctrl-2"), Some(1));
    assert_eq!(step(win, cx, "ctrl-tab"), Some(2));
    assert_eq!(step(win, cx, "ctrl-shift-]"), Some(0), "wraps around");
    assert_eq!(step(win, cx, "ctrl-shift-tab"), Some(2));
    assert_eq!(step(win, cx, "ctrl-9"), Some(2), "an unknown number changes nothing");
    assert_eq!(step(win, cx, "ctrl-w"), Some(1), "closing the last tab shows its neighbour");
    with(win, cx, |app| assert_eq!(app.session.open_tabs, roots[..2]));
    assert_eq!(step(win, cx, "ctrl-shift-t"), Some(2));
    with(win, cx, |app| assert_eq!(app.session.open_tabs.len(), 3));

    with(win, cx, |app| app.close_other_repo_tabs(roots[0]));
    settle(win, cx);
    with(win, cx, |app| assert_eq!((app.repo.root.as_str(), app.session.open_tabs.len()), (roots[0], 1)));

    // Closing the last tab closes the window and remembers the empty workspace.
    keys(win, cx, "ctrl-w");
    assert!(!is_open(win, cx));
    let saved = Session::load();
    assert!(saved.open_tabs.is_empty() && saved.window_bounds.is_some());
}

#[test]
fn moving_a_repository_tab_opens_it_in_one_window_only() {
    let repos = [started(), started()];
    let (first, second) = (repos[0].root.as_str(), repos[1].root.as_str());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[first, second]);
    let move_tab = |win: Win, cx: &mut TestAppContext, path: &str, target: Option<(Win, usize)>| {
        win.update(cx, |app, window, cx| {
            app.move_tab_to_window(WorkspaceTab::Repo(path.into()), window, cx, target);
        })
        .unwrap();
        cx.run_until_parked();
    };

    // A busy window keeps its tab.
    with(win, cx, |app| app.start("Refresh", app.repo.root.clone(), Vec::new(), true));
    move_tab(win, cx, second, None);
    assert_eq!(cx.windows().len(), 1);
    with(win, cx, |app| assert_eq!(app.session.open_tabs.len(), 2));
    settle(win, cx);

    move_tab(win, cx, second, None);
    let other = cx.windows().into_iter().find(|handle| *handle != win.into()).unwrap().downcast::<App>().unwrap();
    settle(other, cx);
    settle(win, cx);
    with(win, cx, |app| {
        assert_eq!((app.repo.root.as_str(), &app.session.open_tabs[..]), (first, &[first.to_string()][..]));
        assert!(app.closed_tabs.is_empty(), "a moved tab is not a closed one");
    });
    with(other, cx, |app| assert_eq!((app.repo.root.as_str(), app.session.open_tabs.len()), (second, 1)));

    // Moving it back empties the second window, so that window closes.
    move_tab(other, cx, second, Some((win, 0)));
    settle(win, cx);
    assert!(!is_open(other, cx));
    with(win, cx, |app| {
        assert_eq!(app.repo.root, second);
        assert_eq!(app.session.open_tabs, [second, first]);
    });

    // A repository that is gone stays where it is.
    std::fs::rename(repos[0].dir.path().join(".git"), repos[0].dir.path().join("gone")).unwrap();
    move_tab(win, cx, first, None);
    with(win, cx, |app| {
        assert!(app.error && app.notice.contains("no longer available"), "{}", app.notice);
        assert_eq!(app.session.open_tabs.len(), 2);
    });
    assert_eq!(cx.windows().len(), 1);
}

#[test]
fn service_data_moves_with_a_tab_but_never_replaces_another_windows() {
    let (repo, other_repo) = (started(), started());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let (same, other) = (open(cx, &[&repo.root]), open(cx, &[&other_repo.root]));
    let project: gitlab::GitLabProject = serde_json::from_str(r#"{"id":7,"name":"app","path_with_namespace":"group/app"}"#).unwrap();
    let pipeline: gitlab::GitLabPipeline = serde_json::from_str(r#"{"id":1,"sha":"abc","status":"success"}"#).unwrap();
    let connect = |app: &mut App, name: &str| {
        app.gitlab_repo_state = gitlab::GitLabRepoState::Connected {
            remote: gitlab::DetectedRemote { host: GitHost::GitLab, remote_name: name.into(), project_path: "group/app".into() },
            project: Box::new(project.clone()),
        };
        app.gitlab_pipelines_by_sha.insert("abc".into(), vec![pipeline.clone()]);
    };
    let name = |app: &App| match &app.gitlab_repo_state {
        gitlab::GitLabRepoState::Connected { remote, .. } => remote.remote_name.clone(),
        _ => String::new(),
    };
    with(win, cx, |app| {
        connect(app, "from");
        app.show_sample_mr_tab();
        let viewer = app.gitlab_mr_viewer.as_mut().unwrap();
        viewer.mr.sha = Some("abc".into());
        viewer.project = git_host::ProjectRef { id: 7, path: "group/app".into() };
        app.open_ai_result_tab("Summary", "# Result", None);
        app.activate_doc_tab(DocTab::GitLabMr);
    });
    with(win, cx, |_| {});
    assert!(super::mouse_tests::bounds(win, cx, "mr-open-pipeline").is_some());
    // From Launchpad, it can belong to another project.
    with(win, cx, |app| app.gitlab_mr_viewer.as_mut().unwrap().project.id = 8);
    with(win, cx, |_| {});
    assert!(super::mouse_tests::bounds(win, cx, "mr-open-pipeline").is_none());
    assert!(super::mouse_tests::bounds(win, cx, "comments-missing").is_none());
    with(win, cx, |app| app.gitlab_mr_viewer.as_mut().unwrap().detail.as_mut().unwrap().notes_complete = false);
    with(win, cx, |_| {});
    assert!(super::mouse_tests::bounds(win, cx, "comments-missing").is_some());

    let move_doc = |cx: &mut TestAppContext, from: Win, doc: DocTab, target: Win| {
        from.update(cx, |app, window, cx| app.move_tab_to_window(WorkspaceTab::Document(doc), window, cx, Some((target, 0)))).unwrap();
        cx.run_until_parked();
    };
    let checked = with(other, cx, |app| app.gitlab_repo_checked_root.clone());
    move_doc(cx, win, DocTab::AiResult, other);
    with(other, cx, |app| {
        assert!(app.ai_result_tab.is_some() && name(app).is_empty() && app.gitlab_pipelines_by_sha.is_empty());
        assert_eq!(app.gitlab_repo_checked_root, checked);
    });
    move_doc(cx, win, DocTab::GitLabMr, same);
    with(same, cx, |app| {
        assert!(app.gitlab_mr_viewer.is_some());
        assert_eq!((name(app).as_str(), app.gitlab_pipelines_by_sha.len()), ("from", 1), "the pipelines come along");
        connect(app, "own");
    });
    move_doc(cx, same, DocTab::GitLabMr, win);
    with(win, cx, |app| assert_eq!(name(app), "from", "this window keeps its own"));

    // A request belongs to its repository, so a window with another one refuses it.
    move_doc(cx, win, DocTab::GitLabMr, other);
    with(other, cx, |app| {
        assert!(app.gitlab_mr_viewer.is_none() && name(app).is_empty() && app.gitlab_pipelines_by_sha.is_empty());
        assert_eq!(app.gitlab_repo_checked_root, checked);
    });
    with(win, cx, |app| assert!(app.gitlab_mr_viewer.is_some()));

    // What still loads here is not copied, because the answer would never reach the other window.
    let remote = gitlab::DetectedRemote { host: GitHost::GitLab, remote_name: "late".into(), project_path: "group/app".into() };
    for detecting in [true, false] {
        with(same, cx, |app| {
            app.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
            app.gitlab_pipelines_by_sha.clear();
        });
        let (_tx, rx) = std::sync::mpsc::channel();
        with(win, cx, |app| {
            if detecting {
                app.gitlab_repo_state = gitlab::GitLabRepoState::Detecting(remote.clone());
            } else {
                connect(app, "from");
                app.gitlab_mrs_bg_rx = Some(rx);
            }
        });
        move_doc(cx, win, DocTab::GitLabMr, same);
        with(same, cx, |app| {
            assert!(app.gitlab_mr_viewer.is_some());
            assert_eq!(app.gitlab_repo_state, gitlab::GitLabRepoState::NotConfigured);
        });
        move_doc(cx, same, DocTab::GitLabMr, win);
    }
}

#[test]
fn all_changed_lines_of_a_file_can_be_read() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let long = format!("+{}\n", "wide words ".repeat(100));
    let set = |cx: &mut TestAppContext, diff: String, cut: bool| {
        with(win, cx, |app| {
            app.show_sample_mr_tab();
            let viewer = app.gitlab_mr_viewer.as_mut().unwrap();
            let mut change = viewer.changes.as_ref().unwrap()[0].clone();
            change.diff = diff;
            viewer.changes = Some(std::rc::Rc::new(Listing::new(vec![change], cut)));
            viewer.detail.as_mut().unwrap().discussions.clear();
        });
        with(win, cx, |_| {});
    };
    use super::mouse_tests::bounds;
    set(cx, "@@ -0,0 +1,1 @@\n+a\n".into(), false);
    assert!(bounds(win, cx, "mr-more-rows-0").is_none() && bounds(win, cx, "files-missing").is_none());
    // The name of the file, the place, and then the line.
    let short = bounds(win, cx, "mr-row-2").unwrap().size.height;
    set(cx, format!("@@ -0,0 +1,1 @@\n{long}"), true);
    assert!(bounds(win, cx, "mr-row-2").unwrap().size.height > short + px(20.), "a long line wraps");
    assert!(bounds(win, cx, "files-missing").is_some());

    set(cx, format!("@@ -0,0 +1,1400 @@\n{}", "+a\n".repeat(1400)), false);
    assert!(bounds(win, cx, "mr-row-2").is_some() && bounds(win, cx, "mr-row-200").is_none(), "only what is on screen is drawn");
    let to_end = |cx: &mut TestAppContext| {
        let rows = with(win, cx, |app| {
            let list = &app.gitlab_mr_viewer.as_ref().unwrap().change_list.list.0;
            list.scroll_to(gpui::ListOffset { item_ix: list.item_count() - 1, offset_in_item: px(0.) });
            list.item_count()
        });
        with(win, cx, |_| {});
        rows
    };
    // The name, the place, the lines, the button and the end.
    for (shown, rows) in [(1250, 253), (2250, 1253)] {
        assert_eq!(to_end(cx), rows);
        assert!(bounds(win, cx, "mr-more-rows-0").is_some());
        with(win, cx, |app| app.gitlab_mr_viewer.as_mut().unwrap().shown_rows.insert(0, shown));
        with(win, cx, |_| {});
        with(win, cx, |app| {
            let top = app.gitlab_mr_viewer.as_ref().unwrap().change_list.list.0.logical_scroll_top().item_ix;
            assert!((1..rows).contains(&top), "the place is kept: {top}");
        });
    }
    assert_eq!(to_end(cx), 1403);
    assert!(bounds(win, cx, "mr-more-rows-0").is_none());
}

#[test]
fn long_lists_draw_only_what_is_on_screen() {
    use super::mouse_tests::bounds;
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let data = gitlab::sample_launchpad_data();
    let check = |cx: &mut TestAppContext, name: &str, first: usize| {
        with(win, cx, |_| {});
        for (index, shown) in [(first, true), (first + 1, true), (first + 300, false)] {
            assert_eq!(bounds(win, cx, &format!("{name}-{index}")).is_some(), shown, "{name} {index}");
        }
        let (one, two) = (bounds(win, cx, &format!("{name}-{first}")).unwrap(), bounds(win, cx, &format!("{name}-{}", first + 1)).unwrap());
        assert!(one.size.height > px(10.) && two.origin.y >= one.bottom(), "{name}: {one:?} {two:?}");
    };
    with(win, cx, |app| {
        app.tab = "Graph".into();
        app.gitlab_repo_state = gitlab::GitLabRepoState::Connected {
            remote: gitlab::DetectedRemote { host: GitHost::GitLab, remote_name: "origin".into(), project_path: "group/app".into() },
            project: Box::new(gitlab::sample_browse_projects().remove(0)),
        };
        app.gitlab_mrs = Listing::new(vec![data.merge_requests[0].clone(); 400], false);
    });
    check(cx, "gitlab-mr-row", 0);
    with(win, cx, |app| {
        app.gitlab_mrs.clear();
        app.gitlab_issues = Listing::new(vec![data.issues[0].clone(); 400], false);
    });
    check(cx, "gitlab-issue-row", 0);
    with(win, cx, |app| {
        let mut data = data.clone();
        data.merge_requests = vec![data.merge_requests[0].clone(); 400];
        app.launchpad_data = Some(data);
        app.tab = "Launchpad".into();
    });
    check(cx, "launchpad", 1);
    with(win, cx, |app| {
        app.tab = "Repository Management".into();
        app.repo_mgmt_tab = "GitLab";
        app.gitlab_account.has_saved_token = true;
        app.gitlab_account.browse_projects = Listing::new(vec![gitlab::sample_browse_projects().remove(0); 400], false);
    });
    check(cx, "project", 0);
    with(win, cx, |app| {
        app.dialog("Clone repository", "");
        app.dialog.as_mut().unwrap().clone_source_tab = "GitLab";
        // Opening the dialog looks for the saved token.
        app.gitlab_account.has_saved_token = true;
    });
    check(cx, "clone-gl-item", 0);
    with(win, cx, |app| app.dialog = None);
    // The end can be reached, and a shorter list is shown from its own end.
    with(win, cx, |app| app.browse_list.0.scroll_to(gpui::ListOffset { item_ix: 399, offset_in_item: px(0.) }));
    with(win, cx, |_| {});
    assert!(bounds(win, cx, "project-399").is_some() && bounds(win, cx, "project-0").is_none());
    with(win, cx, |app| app.gitlab_account.browse_projects = Listing::new(gitlab::sample_browse_projects()[..2].to_vec(), false));
    with(win, cx, |_| {});
    assert!(bounds(win, cx, "project-0").is_some() && bounds(win, cx, "project-1").is_some());
}

/// A repository with many requests and issues, and the window at this height.
fn busy_sidebar(cx: &mut TestAppContext, root: &str, height: f32, zoom: u16) -> Win {
    let win = open_with_height(cx, &[root], height);
    let data = gitlab::sample_launchpad_data();
    with(win, cx, |app| {
        app.tab = "Graph".into();
        app.session.preferences.zoom_percent = zoom;
        app.gitlab_repo_state = gitlab::GitLabRepoState::Connected {
            remote: gitlab::DetectedRemote { host: GitHost::GitLab, remote_name: "origin".into(), project_path: "group/app".into() },
            project: Box::new(gitlab::sample_browse_projects().remove(0)),
        };
        app.gitlab_mrs = Listing::new(vec![data.merge_requests[0].clone(); 90], false);
        app.gitlab_issues = Listing::new(vec![data.issues[0].clone(); 60], false);
    });
    for _ in 0..2 {
        with(win, cx, |_| {});
    }
    win
}

/// Turns the wheel over a place, and draws the result.
fn wheel(win: Win, cx: &mut TestAppContext, position: gpui::Point<gpui::Pixels>, distance: f32) {
    let mut window = gpui::VisualTestContext::from_window(win.into(), cx);
    window.simulate_mouse_move(position, None, gpui::Modifiers::default());
    window.simulate_event(gpui::ScrollWheelEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(distance))),
        ..Default::default()
    });
    for _ in 0..2 {
        with(win, cx, |_| {});
    }
}

#[test]
fn requests_and_issues_share_the_sidebar() {
    use super::mouse_tests::bounds;
    let repo = started();
    let cx = &mut TestAppContext::single();
    for (height, zoom, notes) in [(1100., 100, false), (900., 100, false), (700., 100, false), (700., 150, false), (700., 100, true)] {
        let win = busy_sidebar(cx, &repo.root, height, zoom);
        if notes {
            with(win, cx, |app| {
                app.gitlab_mrs.cut = true;
                app.gitlab_mrs_error = Some("The server did not answer".into());
            });
            with(win, cx, |_| {});
        }
        let case = format!("{height} {zoom} {notes}");
        let get = |cx: &mut TestAppContext, name: &str| bounds(win, cx, name).unwrap_or_else(|| panic!("{name} at {case}"));
        let refs = get(cx, "refs");
        assert!(refs.bottom() <= px(height), "{case}");
        // Two requests fit between the headers.
        assert!(get(cx, "gitlab-mr-row-1").bottom() <= get(cx, "sec-hdr-gitlab-issues").top(), "{case}");
        if height == 1100. {
            assert!(get(cx, "gitlab-issue-row-1").bottom() <= refs.bottom(), "{case}: nothing has to scroll");
        }
        // The wheel over a header scrolls the sidebar, which brings two issues into view.
        wheel(win, cx, refs.origin + point(px(40.), px(12.)), -5000.);
        for name in ["gitlab-issue-row-0", "gitlab-issue-row-1"] {
            let row = get(cx, name);
            assert!(row.top() >= refs.top() && row.bottom() <= refs.bottom(), "{case}: {name} {row:?} in {refs:?}");
        }
        win.update(cx, |_, window, _| window.remove_window()).unwrap();
    }
}

#[test]
fn a_sidebar_list_scrolls_before_the_sidebar() {
    use super::mouse_tests::bounds;
    let repo = started();
    let cx = &mut TestAppContext::single();
    for zoom in [100, 150] {
        let win = busy_sidebar(cx, &repo.root, 700., zoom);
        let refs = bounds(win, cx, "refs").unwrap();
        let header = |cx: &mut TestAppContext| bounds(win, cx, "sec-hdr-gitlab-issues").unwrap().top();
        let start = header(cx);
        // The few local branches do not scroll, so the sidebar does.
        let local = refs.origin + point(px(40.), px(80.));
        wheel(win, cx, local, -40.);
        assert_eq!(header(cx), start - px(40.));
        wheel(win, cx, local, 40.);
        // The last open part is higher than its set height, and has more branches than fit.
        with(win, cx, |app| app.repo.remote_branches = (0..50).map(|n| format!("origin/b{n}")).collect());
        with(win, cx, |_| {});
        let remote = refs.origin + point(px(40.), px(162. + 60.));
        wheel(win, cx, remote, -40.);
        assert_eq!(header(cx), start, "the remote branches scroll");
        wheel(win, cx, remote, -5000.);
        assert_eq!(header(cx), start, "up to their end");
        wheel(win, cx, remote, -40.);
        assert_eq!(header(cx), start - px(40.), "and then the sidebar does");

        with(win, cx, |app| app.gitlab_issues.cut = true);
        wheel(win, cx, refs.origin + point(px(40.), px(12.)), -5000.);
        let end = header(cx);
        let issue = bounds(win, cx, "gitlab-issue-row-0").unwrap();
        wheel(win, cx, issue.center(), -30.);
        assert_eq!((header(cx), bounds(win, cx, "gitlab-issue-row-0").unwrap().top()), (end, issue.top() - px(30.)));
        wheel(win, cx, issue.center(), 30.);
        assert_eq!((header(cx), bounds(win, cx, "gitlab-issue-row-0").unwrap().top()), (end, issue.top()));
        wheel(win, cx, issue.center(), 30.);
        assert_eq!(header(cx), end + px(30.), "the list is at its start");
        wheel(win, cx, refs.origin + point(px(40.), px(12.)), -5000.);
        let note = bounds(win, cx, "list-cut").unwrap().center();
        wheel(win, cx, note, 20.);
        assert_eq!(header(cx), end + px(20.), "a note is not part of the list");
        win.update(cx, |_, window, _| window.remove_window()).unwrap();
    }
}

#[test]
fn long_threads_draw_only_the_comments_on_screen() {
    use super::mouse_tests::bounds;
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let data = gitlab::sample_launchpad_data();
    let thread = |position: bool| {
        let mut thread = gitlab::sample_mr_discussions(142)[0].clone();
        thread.notes.truncate(1);
        thread.notes[0].system = false;
        thread.notes[0].position = position.then(|| gitlab::GitLabDiscussionPosition {
            old_path: None,
            new_path: Some("a.txt".into()),
            old_line: None,
            new_line: Some(1),
        });
        thread
    };
    let note = |system: bool| gitlab::GitLabMrNote {
        id: 1,
        body: "Some **text**".into(),
        author: data.issues[0].author.clone(),
        created_at: String::new(),
        system,
        resolvable: false,
        resolved: None,
    };
    // The first comments are there, the wheel moves the list, and the last one can be reached.
    let check = |cx: &mut TestAppContext, name: &str, last: usize| {
        with(win, cx, |_| {});
        let get = |cx: &mut TestAppContext, index: usize| bounds(win, cx, &format!("{name}-{index}"));
        let (one, two) = (get(cx, 0).unwrap(), get(cx, 1).unwrap());
        assert!(one.size.height > px(30.) && two.top() == one.bottom(), "{name}: {one:?} {two:?}");
        assert!(get(cx, 100).is_none() && get(cx, last).is_none(), "{name}");
        wheel(win, cx, one.center(), -20.);
        assert_eq!(get(cx, 1).unwrap().top(), two.top() - px(20.), "{name}");
        wheel(win, cx, one.center(), -1_000_000.);
        let end = get(cx, last).unwrap();
        assert!(end.bottom() <= px(900.) && get(cx, last + 1).is_none() && get(cx, 0).is_none(), "{name}: {end:?}");
    };
    with(win, cx, |app| {
        app.show_sample_mr_tab();
        let viewer = app.gitlab_mr_viewer.as_mut().unwrap();
        viewer.active_tab = "Overview";
        // Comments on lines are in the other tab.
        viewer.detail.as_mut().unwrap().discussions = (0..600).map(|n| thread(n % 2 == 0)).collect();
    });
    check(cx, "mr-comment", 299);
    with(win, cx, |app| {
        app.show_sample_mr_tab();
        let viewer = app.gitlab_mr_viewer.as_mut().unwrap();
        viewer.active_tab = "Overview";
        let detail = viewer.detail.as_mut().unwrap();
        detail.discussions.clear();
        detail.notes = (0..600).map(|n| note(n % 2 == 0)).collect();
    });
    check(cx, "mr-comment", 299);
    with(win, cx, |app| {
        let issue = data.issues[0].clone();
        app.gitlab_issue_viewer = Some(GitLabIssueViewerState {
            project: issue.project_ref(),
            issue: issue.clone(),
            loading: false,
            detail: Some(gitlab::GitLabIssueDetail { issue, notes: (0..600).map(|n| note(n % 2 == 0)).collect(), notes_complete: true }),
            error: None,
            list: Default::default(),
        });
        app.activate_doc_tab(DocTab::GitLabIssue);
    });
    check(cx, "issue-comment", 299);
    let requests = [data.merge_requests[0].clone(), data.merge_requests[1].clone()];
    with(win, cx, |app| {
        for request in &requests {
            app.launchpad_mr_discussions.insert(request.launchpad_key(), vec![thread(false); 300]);
        }
        app.gitlab_mr_viewer = None;
        app.gitlab_issue_viewer = None;
        app.launchpad_data = Some(data.clone());
        app.tab = "Launchpad".into();
    });
    for request in &requests {
        // Another request starts at its top.
        with(win, cx, |app| app.select_launchpad_mr(request.clone()));
        check(cx, "lp-comment", 299);
    }
    with(win, cx, |app| app.select_launchpad_mr(requests[1].clone()));
    assert!(bounds(win, cx, "lp-comment-299").is_some(), "the same request keeps its place");
}

#[test]
fn a_job_log_opens_at_its_end_and_follows_it() {
    use super::mouse_tests::bounds;
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let job: gitlab::GitLabJob = serde_json::from_str(r#"{"id":1,"name":"test","stage":"test","status":"running"}"#).unwrap();
    let set = |cx: &mut TestAppContext, lines: usize| {
        with(win, cx, |app| {
            let viewer = app.gitlab_pipeline_viewer.as_mut().unwrap();
            // Some are empty, and some take more than one row.
            viewer.log_lines = Some((0..lines).map(|n| if n % 7 == 3 { String::new() } else { format!("{n} {}", "word ".repeat(n % 90)) }).collect());
            (viewer.loading_log, viewer.log_error) = (false, None);
        });
        with(win, cx, |_| {});
    };
    // Whether the last line is in view, and nothing is below it.
    let ends = |cx: &mut TestAppContext, lines: usize| {
        let pane = bounds(win, cx, "pipe-job-log").unwrap();
        bounds(win, cx, &format!("log-line-{}", lines - 1)).is_some_and(|line| {
            (line.bottom() - (pane.bottom() - px(10.))).abs() < px(1.)
        })
    };
    with(win, cx, |app| {
        app.gitlab_repo_state = gitlab::GitLabRepoState::Connected {
            remote: gitlab::DetectedRemote { host: GitHost::GitLab, remote_name: "origin".into(), project_path: "group/app".into() },
            project: Box::new(gitlab::sample_browse_projects().remove(0)),
        };
        app.open_gitlab_pipeline(serde_json::from_str(r#"{"id":1,"status":"running","sha":"abc"}"#).unwrap());
        app.select_gitlab_job(job.clone());
        app.gitlab_job_log_rx = None;
        app.gitlab_pipeline_jobs_rx = None;
    });
    set(cx, 3);
    let pane = bounds(win, cx, "pipe-job-log").unwrap();
    assert_eq!(bounds(win, cx, "log-line-0").unwrap().top(), pane.top() + px(10.), "a short log starts at the top");
    set(cx, 5);
    let height = |cx: &mut TestAppContext, line: usize| bounds(win, cx, &format!("log-line-{line}")).unwrap().size.height;
    assert_eq!(height(cx, 3), height(cx, 0), "an empty line is as high as the others");
    set(cx, 1000);
    assert!(ends(cx, 1000), "it grew past the end of the pane");
    assert!(bounds(win, cx, "log-line-0").is_none());
    set(cx, 1200);
    assert!(ends(cx, 1200));
    // Other panes and the zoom change how much of it fits.
    for zoom in [150, 80, 100] {
        with(win, cx, |app| app.set_zoom(zoom));
        with(win, cx, |_| {});
        assert!(ends(cx, 1200), "{zoom}");
    }

    // Reading further up is not disturbed.
    wheel(win, cx, pane.center(), -30.);
    assert!(ends(cx, 1200), "there is nothing further down");
    wheel(win, cx, pane.center(), 700.);
    assert!(!ends(cx, 1200));
    let place = |cx: &mut TestAppContext| {
        (0..1500).find_map(|n| bounds(win, cx, &format!("log-line-{n}")).map(|line| (n, line.top()))).unwrap()
    };
    let before = place(cx);
    set(cx, 1500);
    assert_eq!(place(cx), before);
    wheel(win, cx, pane.center(), 1_000_000.);
    assert_eq!(place(cx).0, 0, "the start of a long log is there too");
    // Back at the end, it follows again.
    wheel(win, cx, pane.center(), -1_000_000.);
    assert!(ends(cx, 1500));
    set(cx, 1600);
    assert!(ends(cx, 1600));
    // Another job starts at its own end.
    wheel(win, cx, pane.center(), 700.);
    with(win, cx, |app| {
        app.select_gitlab_job(job.clone());
        app.gitlab_job_log_rx = None;
    });
    set(cx, 1600);
    assert!(ends(cx, 1600));
}

#[test]
fn text_is_shortened_to_the_width_it_gets() {
    use gpui::{AvailableSpace, IntoElement, ParentElement, Styled};
    let cx = &mut TestAppContext::single();
    let repo = started();
    let win = open(cx, &[&repo.root]);
    let mut window = gpui::VisualTestContext::from_window(win.into(), cx);
    let title = "Improve a rather long part of the app, AVAVAV To.";
    window.draw(point(px(0.), px(0.)), size(px(500.), px(500.)), |window, cx| {
        let text = gpui::StyledText::new(title);
        let layout = text.layout().clone();
        let mut element = gpui::div().truncate().child(text).into_any_element();
        let mut measure = |width: Option<f32>| {
            let width = width.map_or(AvailableSpace::MaxContent, |width| AvailableSpace::Definite(px(width)));
            let size = element.layout_as_root(size(width, AvailableSpace::MaxContent), window, cx);
            (f32::from(size.width), layout.len())
        };
        let (full, all) = measure(None);
        assert_eq!(all, title.len());
        let (_, narrow) = measure(Some(full / 2.));
        assert!(narrow < all, "{narrow}");
        let (_, narrower) = measure(Some(full / 3.));
        assert!(narrower < narrow, "{narrower}");
        // The whole width is known, but the text that will be painted stays short.
        assert_eq!(measure(None), (full, narrower));
        assert_eq!(measure(Some(full / 3.)).1, narrower);
        assert_eq!(measure(Some(full / 2.)).1, narrow);
        assert_eq!(measure(Some(full)).1, all, "it fits exactly");
        assert_eq!(measure(Some(full * 2.)).1, all);
        assert_eq!(measure(None), (full, all));

        // The same when the whole width was not asked for before: the layout engine remembers its answers.
        let text = gpui::StyledText::new(title);
        let layout = text.layout().clone();
        let mut element = gpui::div().truncate().child(text).into_any_element();
        let height = AvailableSpace::MaxContent;
        element.layout_as_root(size(AvailableSpace::Definite(px(full / 3.)), height), window, cx);
        assert_eq!(layout.len(), narrower);
        let whole = element.layout_as_root(size(AvailableSpace::MaxContent, height), window, cx);
        assert_eq!((f32::from(whole.width), layout.len()), (full, narrower));
        gpui::div()
    });
}

#[test]
fn a_cut_list_says_so() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let data = gitlab::sample_launchpad_data();
    for (requests, issues) in [(false, false), (true, false), (false, true)] {
        with(win, cx, |app| {
            app.tab = "Graph".into();
            app.gitlab_repo_state = gitlab::GitLabRepoState::Connected {
                remote: gitlab::DetectedRemote { host: GitHost::GitLab, remote_name: "origin".into(), project_path: "group/app".into() },
                project: Box::new(gitlab::sample_browse_projects().remove(0)),
            };
            app.gitlab_mrs = Listing::new(data.merge_requests[..1].to_vec(), requests);
            app.gitlab_issues = Listing::new(data.issues[..1].to_vec(), issues);
        });
        with(win, cx, |_| {});
        assert_eq!(super::mouse_tests::bounds(win, cx, "list-cut").is_some(), requests || issues, "{requests} {issues}");
    }
}

#[test]
fn moving_a_document_tab_takes_its_content_along() {
    let repo = started();
    let other_repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let target = open(cx, &[&other_repo.root]);
    let move_doc = |cx: &mut TestAppContext, doc: DocTab, target: Win| {
        win.update(cx, |app, window, cx| {
            app.move_tab_to_window(WorkspaceTab::Document(doc), window, cx, Some((target, 0)));
        })
        .unwrap();
        cx.run_until_parked();
    };
    with(win, cx, |app| {
        app.show_sample_mr_tab();
        app.open_ai_result_tab("Summary", "# Result", None);
    });
    move_doc(cx, DocTab::AiResult, target);
    with(target, cx, |app| {
        assert_eq!(app.ai_result_tab.as_ref().unwrap().text, "# Result");
        assert_eq!(app.active_doc_tab(), Some(DocTab::AiResult));
        assert_eq!(app.ordered_tabs()[0], WorkspaceTab::Document(DocTab::AiResult));
    });
    with(win, cx, |app| {
        assert!(app.ai_result_tab.is_none());
        assert_eq!(app.active_doc_tab(), Some(DocTab::GitLabMr), "the next document is shown");
    });

    // A merge request belongs to its repository, so another repository's window refuses it.
    move_doc(cx, DocTab::GitLabMr, target);
    with(target, cx, |app| assert!(app.gitlab_mr_viewer.is_none()));
    with(win, cx, |app| {
        assert!(app.gitlab_mr_viewer.is_some());
        assert!(app.toasts.iter().any(|toast| toast.title == "Tab kept in this window"));
    });
    // So does a window that already has such a tab.
    with(win, cx, |app| app.open_ai_result_tab("Second", "second", None));
    move_doc(cx, DocTab::AiResult, target);
    with(target, cx, |app| assert_eq!(app.ai_result_tab.as_ref().unwrap().title, "Summary"));
    with(win, cx, |app| assert_eq!(app.ai_result_tab.as_ref().unwrap().title, "Second"));

    keys(win, cx, "ctrl-w ctrl-w");
    with(win, cx, |app| assert!(app.open_doc_tabs().is_empty() && app.tab == "Graph"));
}

#[test]
fn all_windows_are_saved_and_restored() {
    let repos = [started(), started()];
    let cx = &mut TestAppContext::single();
    let first = open(cx, &[&repos[0].root]);
    open(cx, &[&repos[1].root]);
    cx.update(save_open_workspace_windows);
    let mut saved = Session::load();
    assert_eq!(saved.open_tabs, [repos[0].root.clone()]);
    assert_eq!(saved.additional_windows.len(), 1);
    let extra = saved.additional_windows.remove(0);
    extra.apply(&mut saved);
    assert_eq!(saved.active, repos[1].root);

    // Closing one of two windows leaves the other's settings alone. The last one is remembered.
    assert!(close_button(first, cx));
    assert_eq!(Session::load().additional_windows.len(), 1);
    first.update(cx, |_, window, _| window.remove_window()).unwrap();
    let last = cx.windows()[0].downcast::<App>().unwrap();
    assert!(close_button(last, cx));
    let saved = Session::load();
    assert!(saved.additional_windows.is_empty());
    assert_eq!(saved.open_tabs, [repos[1].root.clone()]);
}

#[test]
fn ai_answers_come_back_after_a_restart() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let restart = |cx: &mut TestAppContext| {
        cx.update(save_open_workspace_windows);
        let mut session = Session::load();
        if let Some(extra) = session.additional_windows.pop() {
            extra.apply(&mut session);
        }
        let bounds = WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(1400.), px(900.))));
        for old in cx.windows() {
            old.update(cx, |_, window, _| window.remove_window()).unwrap();
        }
        let win = cx.update(|cx| open_workspace_window(cx, session, bounds, true, None, None, false)).unwrap();
        settle(win, cx);
        win
    };
    let win = open(cx, &[&repo.root]);
    with(win, cx, App::open_past_ai_answers);
    with(win, cx, |app| assert!(app.notice.contains("no AI reviews") && app.ai_result_tab.is_none()));
    with(win, cx, |app| {
        app.open_ai_result_tab("Commit review", "# Commit a\n\nFirst.", Some("Cut".into()));
        app.open_ai_result_tab("Commit review", "# Commit b\n\nSecond.", None);
    });
    let win = restart(cx);
    let ids = with(win, cx, |app| {
        assert_eq!(app.ai_result_tab.as_ref().unwrap().text, "# Commit b\n\nSecond.");
        assert_eq!(app.open_doc_tabs(), [DocTab::AiResult]);
        app.open_past_ai_answers();
        app.ai_past_answers.as_ref().unwrap().iter().map(|answer| answer.id).collect::<Vec<_>>()
    });

    // An older answer opens with its warning, and is the one that comes back.
    click(win, cx, &format!("ai-past-answer-{}", ids[1]));
    let win = restart(cx);
    with(win, cx, |app| {
        let answer = app.ai_result_tab.as_ref().unwrap();
        assert!(answer.subject() == "Commit a" && answer.warning.as_deref() == Some("Cut") && answer.repo == app.repo.root);
        app.open_past_ai_answers();
    });
    click(win, cx, &format!("ai-past-delete-{}", ids[0]));
    with(win, cx, |app| assert_eq!(app.ai_past_answers.as_ref().unwrap().len(), 1));
    assert_eq!(ai_answers::load().unwrap().len(), 1);

    // A closed tab stays closed, but its answer is still there.
    with(win, cx, |app| app.activate_doc_tab(DocTab::AiResult));
    keys(win, cx, "ctrl-w");
    let win = restart(cx);
    with(win, cx, |app| {
        assert!(app.ai_result_tab.is_none());
        app.open_past_ai_answers();
        assert_eq!(app.ai_result_tab.as_ref().unwrap().subject(), "Commit a");
        app.open_ai_result_tab("Commit review", "# Commit c", None);
        app.open_past_ai_answers();
    });

    // Deleting the open answer shows the next one. The tab closes after the last.
    let delete_open = |cx: &mut TestAppContext| {
        let id = with(win, cx, |app| app.session.ai_answer.unwrap());
        click(win, cx, &format!("ai-past-delete-{id}"));
        id
    };
    let deleted = delete_open(cx);
    with(win, cx, |app| {
        let open = app.ai_result_tab.as_ref().unwrap();
        assert!(open.subject() == "Commit a" && app.session.ai_answer == Some(open.id));
        assert_eq!(app.ai_past_answers.as_ref().unwrap().len(), 1, "the list stays open");
    });
    delete_open(cx);
    with(win, cx, |app| {
        assert!(app.ai_result_tab.is_none() && app.ai_past_answers.is_none() && app.session.ai_answer.is_none());
        assert_eq!(app.tab, "Graph");
        // As when another window deleted it.
        app.session.ai_answer = Some(deleted);
    });
    let win = restart(cx);
    with(win, cx, |app| assert!(app.ai_result_tab.is_none() && app.session.ai_answer.is_none()));
}

#[test]
fn an_answer_that_cannot_be_saved_is_still_shown() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    std::fs::create_dir(session_file_path().with_file_name("ai-answers.json")).unwrap();
    with(win, cx, |app| {
        app.open_ai_result_tab("Commit review", "# Commit a", None);
        assert_eq!(app.ai_result_tab.as_ref().unwrap().subject(), "Commit a");
        assert!(app.session.ai_answer.is_none());
        assert!(app.toasts.iter().any(|toast| toast.title == "Could not keep the AI answer"));
        app.open_past_ai_answers();
        assert!(app.error && app.notice.contains("Could not read"));
    });
}

#[test]
fn the_review_window_selects_and_copies_text() {
    let cx = &mut TestAppContext::single();
    let text = "# Title\n\nSome **bold** text.\n\n- item\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\n> quote\n\n```rust\nlet x = 1;\n```\n\n---\n\n- [x] done\n1. first";
    cx.update(|cx| review::show("Notes", "old", cx)).unwrap();
    cx.update(|cx| review::show("Notes", text, cx)).unwrap();
    assert_eq!(cx.windows().len(), 1, "the window is reused");
    let win = cx.windows()[0];
    cx.simulate_keystrokes(win, "ctrl-c");
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), text, "without a selection everything is copied");
    cx.simulate_keystrokes(win, "ctrl-a ctrl-c");
    let copied = cx.read_from_clipboard().unwrap().text().unwrap();
    for part in ["Title", "Some bold text.", "item", "quote", "let x = 1;", "first"] {
        assert!(copied.contains(part), "{part} is missing from {copied}");
    }
    cx.update(|cx| review::show("Notes", "### [High] It `crashes`\n\n- Low: wording", cx)).unwrap();
    cx.simulate_keystrokes(win, "ctrl-a ctrl-c");
    let copied = cx.read_from_clipboard().unwrap().text().unwrap();
    assert_eq!(copied, "High: It crashes\n\nLow: wording", "badges are copied as words");
    cx.simulate_keystrokes(win, "escape");
    assert!(cx.windows().is_empty());
}

/// A repository with most things a screen has to show, including awkward names and lines.
pub(super) fn busy_repo() -> Fixture {
    let repo = started();
    repo.git(&["switch", "-c", "feature/日本語"]);
    commit_file(&repo.root, "naïve 🎉.rs", "fn main() {\n\tlet s = \"é\";\n}\n", "Feature 🎉 with a very long subject that goes on and on and on for longer than any column can possibly show it");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "deleted.txt", "bye\n", "main work");
    repo.git(&["merge", "--no-ff", "-m", "Merge feature", "feature/日本語"]);
    repo.git(&["tag", "-a", "v1.0", "-m", "Release"]);
    std::fs::write(repo.dir.path().join("image.png"), include_bytes!("../../assets/icon_128.png")).unwrap();
    std::fs::write(repo.dir.path().join("data.bin"), [0u8, 159, 146, 150]).unwrap();
    repo.git(&["add", "."]);
    repo.git(&["commit", "-m", "Binary files"]);
    repo.write("a.txt", "stashed\n");
    repo.git(&["stash", "push", "-m", "Work é"]);
    std::fs::create_dir_all(repo.dir.path().join("src/deep")).unwrap();
    repo.write("src/deep/new.py", "def f():\r\n    return '🎉'\r\n");
    repo.write("a.txt", &format!("one\n{}\n\tétabs\n", "long 🎉 ".repeat(400)));
    repo.write("naïve 🎉.rs", "fn main() {\n\tlet s = \"è\";\n\t// more\n}\n");
    repo.git(&["add", "naïve 🎉.rs"]);
    repo.git(&["rm", "deleted.txt"]);
    std::fs::write(repo.dir.path().join("image.png"), b"\x89PNG changed\0").unwrap();
    repo
}

/// Draws the window at several sizes and zoom levels.
fn draw(win: Win, cx: &mut TestAppContext, what: &str) {
    for (width, height, zoom) in [(1400., 900., 100), (1000., 650., 200), (2600., 1400., 50)] {
        cx.simulate_window_resize(win.into(), size(px(width), px(height)));
        with(win, cx, |app| app.session.preferences.zoom_percent = zoom);
        cx.run_until_parked();
        assert!(is_open(win, cx), "{what}");
    }
}

fn show(win: Win, cx: &mut TestAppContext, what: &str, change: impl FnOnce(&mut App)) {
    with(win, cx, change);
    draw(win, cx, what);
}

#[test]
fn graph_sidebar_and_menus_can_be_drawn() {
    let repo = busy_repo();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    draw(win, cx, "graph");
    show(win, cx, "all columns", |app| {
        let prefs = &mut app.session.preferences;
        (prefs.show_col_author, prefs.show_col_date, prefs.show_col_sha) = (true, true, true);
        prefs.show_ignored_files = true;
        app.graph_columns_open = true;
        app.tree_view = true;
        app.activity_open = true;
        app.commit_options_open = true;
    });
    let commits = with(win, cx, |app| app.repo.commits.len());
    for index in 0..commits {
        show(win, cx, "commit", |app| app.select_commit(index));
    }
    show(win, cx, "stash", |app| app.select_stash("stash@{0}"));
    show(win, cx, "stash form", |app| {
        app.working_tree();
        app.stash_tab_active = true;
    });
    show(win, cx, "commit comparison", |app| {
        app.select_commit(0);
        app.compare_commit = Some(2);
    });
    show(win, cx, "commit menu", |app| {
        app.compare_commit = None;
        app.commit_menu = Some(CommitContextMenu { commit_index: 1, x: 1390., y: 880., reset_submenu: true });
    });
    for (path, staged, untracked, commit_sha) in [("a.txt", false, false, None), ("src/deep/new.py", false, true, None), ("a.txt", true, false, Some("HEAD".to_string()))] {
        show(win, cx, "file menu", |app| {
            app.commit_menu = None;
            app.file_menu = Some(FileContextMenu { path: path.into(), staged, untracked, commit_sha, x: 5., y: 5. });
        });
    }
    for (kind, value) in [("branch", "main"), ("branch", "feature/日本語"), ("remote", "origin/main"), ("tag", "v1.0"), ("stash", "stash@{0}")] {
        show(win, cx, kind, |app| {
            app.file_menu = None;
            app.ref_menu = Some(RefContextMenu { kind, value: value.into(), x: 300., y: 300. });
        });
    }
    show(win, cx, "tab menu", |app| {
        app.ref_menu = None;
        app.tab_menu = Some(TabContextMenu { path: app.repo.root.clone(), x: 100., y: 20. });
    });
    for hovered in [HoveredTab::RepositoryManagement, HoveredTab::Launchpad, HoveredTab::Repo(repo.root.clone()), HoveredTab::NewTab, HoveredTab::Toolbar("pull")] {
        show(win, cx, "tooltip", |app| {
            app.tab_menu = None;
            app.hovered_tab = Some((hovered, 100.));
        });
    }
    show(win, cx, "hover cards", |app| {
        app.hovered_tab = None;
        app.hovered_commit = Some((1, 500., 400.));
        app.hovered_ref_commit = Some((1, 500., 400.));
    });
    let popovers: [fn(&mut App); 4] = [
        |app| app.repo_menu_open = true,
        |app| app.branch_menu_open = true,
        |app| app.pull_menu_open = true,
        |app| {
            app.ui_tuner_open = true;
            app.font_picker_open = Some(UiFontRole::Code);
        },
    ];
    for popover in popovers {
        keys(win, cx, "escape");
        show(win, cx, "popover", popover);
    }
    let intents = [UpstreamPromptIntent::Push, UpstreamPromptIntent::ForcePush, UpstreamPromptIntent::SetUpstreamOnly];
    for intent in intents {
        show(win, cx, "upstream prompt", |app| {
            app.ui_tuner_open = false;
            app.toolbar_prompt = Some(ToolbarPrompt::SetUpstream {
                local_branch: "main".into(),
                remote: "origin".into(),
                remote_dropdown_open: true,
                intent,
                error: Some("No such remote".into()),
            });
        });
    }
    for stale_lease in [false, true] {
        show(win, cx, "rejected push", |app| {
            app.toolbar_prompt = Some(ToolbarPrompt::PushRejected { branch: "main".into(), remote: Some("origin".into()), remote_branch: Some("main".into()), stale_lease });
        });
    }
    show(win, cx, "git console and toasts", |app| {
        app.toolbar_prompt = Some(ToolbarPrompt::NoRemote { op: "push" });
        app.open_git_console();
        for variant in [ToastVariant::Success, ToastVariant::Error, ToastVariant::Info, ToastVariant::Warning, ToastVariant::Loading] {
            app.push_toast(variant, "Title é", "Content 🎉", 5000);
        }
    });
    show(win, cx, "collapsed panels", |app| {
        app.sidebar_collapsed = true;
        app.inspector_collapsed = true;
    });
    assert_eq!(repo.git(&["stash", "list"]).lines().count(), 1, "drawing changes nothing");
}

#[test]
fn every_kind_of_diff_can_be_drawn() {
    let repo = busy_repo();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let files = [("a.txt", false), ("naïve 🎉.rs", true), ("deleted.txt", true), ("src/deep/new.py", false), ("image.png", false), ("data.bin", false), ("missing.txt", false)];
    for layout in [DiffLayout::Split, DiffLayout::Inline, DiffLayout::Hunks] {
        for wrap in [false, true] {
            with(win, cx, |app| {
                app.session.diff_layout = layout;
                app.session.preferences.word_wrap = wrap;
                app.session.preferences.show_minimap = !wrap;
                app.session.ignore_whitespace = wrap;
            });
            for (file, staged) in files {
                show(win, cx, file, |app| app.select_file(file.into(), staged));
            }
        }
    }
    show(win, cx, "selected lines", |app| {
        app.select_file("naïve 🎉.rs".into(), true);
        app.diff_line_selection = Some((0, 2, true));
        app.hovered_diff_line = Some((1, true));
        app.diff_line_menu = Some(DiffLineContextMenu { targets: vec![1, 2], is_multi: true, reverse: true, x: 400., y: 300. });
    });
    show(win, cx, "file view", |app| {
        app.diff_line_menu = None;
        app.show_selected_file();
    });
    show(win, cx, "blame", |app| {
        app.select_file("a.txt".into(), false);
        app.toggle_blame();
    });
    show(win, cx, "file history", |app| {
        app.toggle_blame();
        app.open_file_history();
    });
    show(win, cx, "editor", |app| {
        app.open_file_history();
        app.open_file_editor("a.txt".into());
        app.open_editor_find(true);
    });
    show(win, cx, "merge editor", |app| {
        app.close_editor_find();
        app.close_file_editor();
        app.merge = Some(git::ConflictEdit::sample_for_preview());
        app.merge_show_base = true;
    });
    show(win, cx, "merge editor, wrapped", |app| {
        app.merge_wrap_lines = true;
        app.merge_expand_context = true;
    });
}

#[test]
fn every_dialog_and_tool_can_be_drawn() {
    let repo = busy_repo();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let dialogs = [
        ("Create branch", ""), ("Create branch at commit", ""), ("Create branch from stash", ""), ("Rename branch", "main"),
        ("Create tag", ""), ("Create tag at commit", ""), ("Add remote", ""), ("Edit remote URL", "origin"), ("Add worktree", ""),
        ("Add submodule", ""), ("Add to .gitignore", "a.txt"), ("Save stash", ""), ("Edit stash message", "stash@{0}"),
        ("Clone repository", ""), ("Clone repository", "https://example.com/a.git"), ("Merge branch", "feature/日本語"),
        ("Rebase onto branch", "feature/日本語"), ("Git Credentials", ""), ("Branch actions", "main"),
        ("Remote branch actions", "origin/main"), ("Tag actions", "v1.0"), ("Remove worktree", "/tmp/x"), ("Open worktree", "/tmp/x"), ("Clean up missing worktrees", ""), ("Commit actions", ""),
        ("Stash actions", "stash@{0}"), ("Commit Failed", "\u{1b}[31mlint failed\u{1b}[0m\nüber"), ("Details", "text"),
        ("Reset Hard", "HEAD~1"), ("Reset Soft", "HEAD~1"), ("Discard all changes", ""), ("Discard file changes", "a.txt"),
        ("Discard unsaved edits", "draft"), ("Quit while Git is working", "“Merge” is still running."), ("Delete branch", "feature/日本語"), ("Force delete branch", "feature/日本語"),
        ("Delete tag", "v1.0"), ("Drop stash", "stash@{0}"), ("Pop stash", "stash@{0}"), ("Clear all stashes", ""),
        ("Cherry-pick commit", "HEAD"), ("Revert commit", "HEAD"), ("Drop commit", "HEAD"), ("Commit without Git hooks", ""),
    ];
    for (kind, value) in dialogs {
        show(win, cx, kind, |app| app.dialog(kind, value));
        with(win, cx, |app| assert_eq!(app.dialog.as_ref().unwrap().kind, kind));
    }
    keys(win, cx, "escape");
    type Open = fn(&mut App);
    let tools: [(&str, Open); 12] = [
        ("question", |app| {
            app.session.preferences.ai.enabled = true;
            app.ai_question = "wo ist é?".into();
            app.open_ai_question();
        }),
        ("palette", App::toggle_command_palette),
        ("shortcuts", |app| app.shortcuts_open = true),
        ("reflog", App::open_reflog),
        ("statistics", App::open_repo_stats),
        ("git flow", |app| app.gitflow_open = true),
        ("lfs", |app| app.lfs_open = true),
        ("bisect", |app| app.bisect_open = true),
        ("config", App::open_git_config),
        ("actions", |app| app.actions_open = true),
        ("search", |app| {
            app.open_grep();
            app.grep_query = "é".into();
            app.run_grep();
        }),
        ("rebase", |app| {
            let base = app.repo.commits.last().unwrap().id.clone();
            app.open_interactive_rebase(&base);
        }),
    ];
    for (name, open) in tools {
        show(win, cx, name, open);
        with(win, cx, |app| assert!(app.has_modal_open(), "{name} did not open: {}", app.notice));
        keys(win, cx, "escape");
        with(win, cx, |app| assert!(!app.has_modal_open(), "Escape must close {name}"));
    }
    show(win, cx, "AI plan", |app| {
        app.ai_compose = Some(AiComposeState {
            repo_root: app.repo.root.clone(),
            expected_head: None,
            expected_index_tree: None,
            committed_deltas: HashMap::new(),
            title: "Compose".into(),
            subtitle: "Plan".into(),
            commits: vec![ai::ComposedCommit { summary: "Add é".into(), body: "Why".into(), hunks: vec!["H1".into()], files: vec!["H1 · a.txt".into()] }],
            hunks: Vec::new(),
            can_apply: true,
            recompose_head: false,
            ungrouped_files: vec!["H2 (b.txt)".into()],
            warning: Some("Cut".into()),
        });
    });
    assert_eq!(repo.git(&["status", "--porcelain"]).lines().count(), 5, "drawing changes nothing");
}

#[test]
fn preferences_and_gitlab_screens_can_be_drawn() {
    let repo = busy_repo();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, App::open_preferences);
    for section in ["General", "Profiles", "Integrations", "SSH", "AI", "External Tools", "UI Customization", "Commit Signing", "Editor", "In-App Terminal"] {
        show(win, cx, section, |app| app.prefs_section = section);
    }
    show(win, cx, "GitHub settings", |app| app.open_integration(GitHost::GitHub));
    for provider in ai::AiProvider::API_PROVIDERS.into_iter().chain(ai::AiProvider::AGENT_PROVIDERS) {
        show(win, cx, "AI provider", |app| {
            app.prefs_section = "AI";
            app.session.preferences.ai.enabled = true;
            app.session.preferences.ai.select_provider(provider);
        });
    }
    show(win, cx, "empty launchpad", |app| {
        app.settings = false;
        app.tab = "Launchpad".into();
    });
    with(win, cx, |app| {
        let data = gitlab::sample_launchpad_data();
        let mr = data.merge_requests[0].clone();
        app.launchpad_mr_discussions.insert(mr.launchpad_key(), gitlab::sample_mr_discussions(mr.iid));
        app.session.launchpad_pinned.push(mr.launchpad_key());
        app.session.launchpad_snoozed.push(data.issues[0].launchpad_key());
        app.launchpad_selected_mr = Some(mr);
        app.launchpad_data = Some(data);
    });
    for section in ["All", "Merge Requests", "Issues", "WIPs", "Snoozed"] {
        for involvement in ["Mine", "Created by Me", "Assigned to Me", "Needs my review"] {
            show(win, cx, section, |app| {
                app.launchpad_section = section;
                app.launchpad_involvement = involvement;
            });
        }
    }
    for tab in ["Repositories", "GitLab", "GitHub"] {
        show(win, cx, "repository list", |app| {
            app.tab = "Repository Management".into();
            app.repo_mgmt_tab = tab;
            app.gitlab_account.browse_projects = Listing::new(gitlab::sample_browse_projects(), true);
            app.github_account.browse_projects = Listing::new(gitlab::sample_browse_projects(), true);
            app.github_account.has_saved_token = true;
        });
    }
    show(win, cx, "merge request changes", App::show_sample_mr_tab);
    for tab in ["Overview", "Changes", "Discussion"] {
        show(win, cx, tab, |app| app.gitlab_mr_viewer.as_mut().unwrap().active_tab = tab);
    }
    let pipeline: gitlab::GitLabPipeline = serde_json::from_str(r#"{"id":1,"sha":"abc","ref":"main","status":"running"}"#).unwrap();
    let jobs: Vec<gitlab::GitLabJob> = serde_json::from_str(r#"[{"id":1,"name":"build é","stage":"build","status":"success","duration":61.5},{"id":2,"name":"test","stage":"test","status":"failed","allow_failure":true}]"#).unwrap();
    for loaded in [false, true] {
        show(win, cx, "pipeline", |app| {
            app.gitlab_pipeline_viewer = Some(GitLabPipelineViewerState {
                pipeline: pipeline.clone(),
                loading_jobs: !loaded,
                final_jobs_loaded: loaded,
                jobs: if loaded { jobs.clone() } else { Vec::new() },
                jobs_error: (!loaded).then(|| "offline".into()),
                selected_job: loaded.then(|| jobs[1].clone()),
                loading_log: false,
                log_lines: loaded.then(|| vec!["\u{1b}[31mFAILED\u{1b}[0m 🎉\r".into(), String::new()]),
                log_list: Default::default(),
                log_error: None,
            });
            app.activate_doc_tab(DocTab::GitLabPipeline);
        });
    }
    show(win, cx, "issue", |app| {
        let issue = gitlab::sample_launchpad_data().issues.remove(0);
        app.gitlab_issue_viewer = Some(GitLabIssueViewerState {
            project: issue.project_ref(),
            issue: issue.clone(),
            loading: false,
            detail: Some(gitlab::GitLabIssueDetail { issue, notes: Vec::new(), notes_complete: true }),
            error: None,
            list: Default::default(),
        });
        app.activate_doc_tab(DocTab::GitLabIssue);
    });
    show(win, cx, "AI result", |app| app.open_ai_result_tab("Résumé", "# é\n\n- a\n\n```rust\nfn x() {}\n```", Some("Cut".into())));
}

#[test]
fn a_real_conflict_and_an_empty_workspace_can_be_drawn() {
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "a.txt", "theirs 🎉\n", "theirs");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "a.txt", "ours é\n", "ours");
    assert!(git::run(&repo.root, &["merge", "topic"]).is_err());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    draw(win, cx, "merge in progress");
    show(win, cx, "conflict", |app| app.resolve_file("a.txt".into()));
    with(win, cx, |app| {
        assert!(app.merge.is_some(), "{}", app.notice);
        let edit = app.merge.as_mut().unwrap();
        edit.text = "both\n".into();
    });
    keys(win, cx, "ctrl-s");
    settle(win, cx);
    assert_eq!(repo.read("a.txt"), "both\n");

    let empty = Fixture::new();
    let win = open(cx, &[&empty.root]);
    draw(win, cx, "repository without commits");
    let win = open(cx, &[]);
    draw(win, cx, "no repository");
    with(win, cx, |app| assert!(!app.real()));
}

#[test]
fn a_very_long_file_wraps_without_drawing_all_of_it() {
    let repo = started();
    let text: String = (0..60_000).map(|n| format!("row {n}\n")).collect();
    commit_file(&repo.root, "long.txt", &text, "long");
    commit_file(&repo.root, "app.min.js", &"var a=1;".repeat(100_000), "minified");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let started = std::time::Instant::now();
    for path in ["app.min.js", "long.txt"] {
        for wrap in [false, true] {
            with(win, cx, |app| {
                app.session.preferences.word_wrap = wrap;
                app.select_commit(if path == "long.txt" { 1 } else { 0 });
                app.select_file(path.into(), false);
            });
            with(win, cx, |app| {
                app.file_view = true;
                app.show_selected_file();
            });
            with(win, cx, |app| app.toggle_blame());
            with(win, cx, |app| {
                assert!(app.blame_lines.as_ref().unwrap().is_ok());
                app.toggle_blame();
            });
        }
    }
    assert!(started.elapsed() < Duration::from_secs(40), "{:?}", started.elapsed());

    // Search moves to its match in a wrapped file too.
    with(win, cx, |app| {
        app.file_view = true;
        app.show_selected_file();
    });
    with(win, cx, |app| {
        app.diff_search = "row 45678".into();
        app.jump_diff_search(true);
        assert_eq!(app.wrapped_list.logical_scroll_top().item_ix, 45_678);
        // The place is kept when the file changes.
        app.file_contents = Some(Ok(format!("{text}one more")));
    });
    with(win, cx, |app| assert_eq!(app.wrapped_list.logical_scroll_top().item_ix, 45_678));
}

#[test]
fn a_slow_blame_appears_when_it_is_ready_unless_it_was_closed() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    for close in [false, true] {
        let (tx, rx) = std::sync::mpsc::channel();
        with(win, cx, |app| {
            app.file = "a.txt".into();
            app.blame_lines = Some(Ok(Vec::new()));
            app.blame_rx = Some(rx);
        });
        with(win, cx, |app| {
            assert!(!app.poll_blame());
            if close {
                app.toggle_blame();
            }
        });
        let _ = tx.send(git::file_blame_lines(&repo.root, "HEAD", "a.txt"));
        with(win, cx, |app| {
            assert_eq!(app.poll_blame(), !close);
            assert!(app.blame_rx.is_none());
            assert_eq!(app.blame_lines.as_ref().map(|lines| lines.as_ref().unwrap().len()), (!close).then_some(1));
        });
    }
}

#[test]
fn a_repository_that_cannot_be_reopened_is_explained() {
    let (good, bad) = (started(), started());
    bad.write(".git/config", "[core\nbad");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&good.root, &bad.root, "/no/such/folder"]);
    with(win, cx, |app| {
        assert_eq!(app.session.open_tabs, std::slice::from_ref(&good.root));
        let toast = app.toasts.iter().find(|toast| toast.title.contains("reopen")).expect("a message");
        assert!(toast.content.contains("bad config") && toast.content.contains("/no/such/folder: The folder was not found."), "{}", toast.content);
    });
}

#[test]
fn a_long_conflicted_file_draws_only_what_is_shown_and_jumps_to_each_conflict() {
    let repo = started();
    let text = |side: &str| -> String {
        (0..3000).map(|n| if n % 1000 == 500 { format!("{side} {n}\n") } else { format!("line {n}\n") }).collect()
    };
    repo.write("long.txt", &text("base"));
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "base"]);
    repo.git(&["switch", "-c", "other"]);
    repo.write("long.txt", &text("theirs"));
    repo.git(&["commit", "-am", "theirs"]);
    repo.git(&["switch", "main"]);
    repo.write("long.txt", &text("ours"));
    repo.git(&["commit", "-am", "ours"]);
    assert!(git::run(&repo.root, &["merge", "other"]).is_err());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.merge_expand_context = true;
        app.resolve_file("long.txt".into());
    });
    with(win, cx, |app| assert_eq!(app.merge_list.logical_scroll_top().item_ix, 0));
    let mut places = Vec::new();
    for _ in 0..2 {
        crate::app::mouse_tests::click(win, cx, "merge-next-hunk");
        places.push(with(win, cx, |app| app.merge_list.logical_scroll_top().item_ix));
    }
    assert!(places[0] > 1400 && places[1] > places[0] + 900, "{places:?}");
    crate::app::mouse_tests::click(win, cx, "hunk-ours-5");
    with(win, cx, |app| {
        assert_eq!(app.merge_list.logical_scroll_top().item_ix, places[1], "choosing a side does not scroll");
        assert!(app.merge.as_ref().unwrap().text.contains("ours 2500"));
        app.merge_expand_context = false;
    });
    with(win, cx, |app| assert!(app.merge_list.logical_scroll_top().item_ix < 40));
    crate::app::mouse_tests::click(win, cx, "hunk-theirs-5");
    // The output follows the cursor.
    with(win, cx, |app| app.editing = Some(Field::Merge));
    keys(win, cx, "cmd-down");
    with(win, cx, |_| {});
    with(win, cx, |app| {
        assert!(app.merge_output_scroll.offset().y < px(-10_000.));
        let edit = app.merge.as_mut().unwrap();
        edit.text = "wide ".repeat(400);
        app.cursor = edit.text.len();
        app.reveal_cursor.set(true);
    });
    with(win, cx, |_| {});
    with(win, cx, |app| assert!(app.merge_output_scroll.offset().x < px(-5_000.), "it scrolls sideways too"));
}

#[test]
fn a_long_file_is_edited_where_it_is_clicked() {
    let repo = started();
    repo.write("long.txt", &(0..20_000).map(|n| format!("row {n}\n")).collect::<String>());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.open_file_editor("long.txt".into()));
    keys(win, cx, "cmd-down");
    with(win, cx, |_| {});
    let line_of = |app: &App, cursor: usize| app.file_editor.as_ref().unwrap().text[..cursor].matches('\n').count();
    let end = with(win, cx, |app| {
        assert!(app.editor_vscroll.offset().y < px(-100_000.), "the end is scrolled into view");
        app.cursor
    });
    let (place, height) = with(win, cx, |app| {
        assert_eq!(line_of(app, end), 20_000);
        let layout = app.active_text_layout.borrow();
        let layout = &layout.as_ref().unwrap().1;
        assert!(layout.position_for_index(0).is_none(), "the start is not laid out");
        (layout.position_for_index(end).unwrap(), layout.line_height())
    });
    let at = gpui::point(place.x + px(12.), place.y - height * 2.5);
    let mut window = gpui::VisualTestContext::from_window(win.into(), cx);
    window.simulate_click(at, Default::default());
    type_text(win, cx, "!");
    with(win, cx, |app| {
        assert_eq!(line_of(app, app.cursor), 19_997);
        let text = &app.file_editor.as_ref().unwrap().text;
        assert!(text.lines().nth(19_997).unwrap().contains('!') && text.matches('!').count() == 1);
    });
}

#[test]
fn a_long_interactive_rebase_draws_only_the_commits_on_screen() {
    use crate::app::mouse_tests::{bounds, click};
    let repo = started();
    let base = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    for n in 0..60 {
        repo.git(&["commit", "--allow-empty", "-m", &format!("step {n}")]);
    }
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.open_interactive_rebase(&base));
    with(win, cx, |_| {});
    assert!(bounds(win, cx, "ireb-act-0").is_some() && bounds(win, cx, "ireb-act-50").is_none());
    let subject = |app: &App, at: usize| app.interactive_rebase.as_ref().unwrap().steps[at].subject.clone();
    let first = with(win, cx, |app| {
        app.rebase_list.scroll_to(gpui::ListOffset { item_ix: 50, offset_in_item: px(0.) });
        subject(app, 50)
    });
    // Buttons act on the commit they are next to, and the list stays where it is.
    click(win, cx, "ireb-dn-50");
    click(win, cx, "ireb-act-51");
    type_text(win, cx, " again");
    with(win, cx, |app| {
        assert_eq!(subject(app, 51), first);
        let step = &app.interactive_rebase.as_ref().unwrap().steps[51];
        assert_eq!((step.action, step.new_message.as_str()), ("reword", format!("{first} again").as_str()));
        assert_eq!(app.rebase_list.logical_scroll_top().item_ix, 50);
    });
    let (row, next) = (bounds(win, cx, "ireb-act-51").unwrap(), bounds(win, cx, "ireb-act-52").unwrap());
    assert!(next.top() - row.top() > px(60.), "the new subject has its own line");
    // Opening it again starts at the top.
    click(win, cx, "cancel-irebase");
    with(win, cx, |app| app.open_interactive_rebase(&base));
    with(win, cx, |app| assert_eq!(app.rebase_list.logical_scroll_top().item_ix, 0));
}

#[test]
fn slow_line_counts_appear_later_unless_something_else_was_selected() {
    let repo = started();
    repo.write("a.txt", "one\ntwo\n");
    repo.git(&["commit", "-am", "more"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    for (switch, expected) in [(false, Some((7, 0))), (true, None)] {
        let (tx, rx) = std::sync::mpsc::channel();
        with(win, cx, |app| {
            app.select_commit(0);
            assert_eq!(app.commit_files, ["a.txt"]);
            app.commit_file_stats.clear();
            app.stats_rx = Some((app.shown_changes(), rx));
        });
        with(win, cx, |app| {
            assert!(!app.poll_changed_lines() && app.stats_rx.is_some());
            if switch {
                app.working_tree();
                app.commit_file_stats.clear();
            }
        });
        let _ = tx.send(Ok([("a.txt".to_owned(), (7, 0))].into()));
        with(win, cx, |app| {
            assert!(app.poll_changed_lines() && app.stats_rx.is_none());
            assert_eq!(app.commit_file_stats.get("a.txt").copied(), expected);
        });
    }
}

#[test]
fn a_very_long_line_is_laid_out_in_pieces_that_fit_together() {
    let repo = started();
    // The accented and wide characters fall around the places where the line is cut.
    let line = format!("{}é日本e\u{301}👩‍👩‍👧 {}\tend", "var a=1;".repeat(255), "let b = 2; é".repeat(3000));
    repo.write("long.js", &format!("{line}\nshort\n"));
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.open_file_editor("long.js".into()));
    keys(win, cx, "end");
    with(win, cx, |_| {});
    let end = with(win, cx, |app| {
        assert_eq!(app.cursor, line.len());
        assert!(app.editor_hscroll.offset().x < px(-10_000.), "the end is scrolled into view");
        let layout = app.active_text_layout.borrow();
        let layout = &layout.as_ref().unwrap().1;
        let place = |index: usize| layout.position_for_index(index).unwrap();
        let mut last = place(0).x;
        for (index, _) in line.char_indices().skip(1) {
            let x = place(index).x;
            assert!(x >= last && x - last < px(60.), "{index}: {last:?} {x:?}");
            // Clicking just right of a character's edge finds that character.
            if line.as_bytes()[index].is_ascii_alphanumeric() && line.as_bytes()[index - 1].is_ascii() {
                let found = layout.index_for_position(gpui::point(x + px(1.), place(0).y + px(2.)));
                assert!(found == index, "{found} {index}");
            }
            last = x;
        }
        place(line.len())
    });
    gpui::VisualTestContext::from_window(win.into(), cx).simulate_click(end + gpui::point(px(-1.), px(4.)), Default::default());
    type_text(win, cx, "!");
    with(win, cx, |app| {
        let text = &app.file_editor.as_ref().unwrap().text;
        assert!(text.starts_with(&line[..line.len() - 1]) && text.contains("en!d"), "{}", &text[line.len() - 5..]);
    });
}

#[test]
fn a_slow_search_shows_its_results_later_unless_it_was_closed() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let hit = || vec![("a.txt".to_string(), 1, "one".to_string())];
    for close in [true, false] {
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = git::Cancel::default();
        with(win, cx, |app| {
            app.open_grep();
            app.grep_rx = Some(GrepSearch { query: "one".into(), rx, cancel: cancel.clone() });
        });
        with(win, cx, |app| {
            assert!(!app.poll_grep());
            // Searching for the same again does not start another.
            app.grep_query = "one".into();
            app.run_grep();
            assert!(app.grep_rx.is_some() && app.grep_results.is_empty() && !cancel.requested());
            app.grep_open = !close;
        });
        let _ = tx.send(Ok(hit()));
        with(win, cx, |app| {
            assert!(app.poll_grep() && app.grep_rx.is_none() && cancel.requested());
            assert_eq!(app.grep_results, if close { vec![] } else { hit() });
            assert_eq!(app.grep_searched.is_some(), !close);
        });
    }
    // The results of another repository are not offered.
    with(win, cx, |app| {
        app.grep_root = "/elsewhere".into();
        app.open_grep();
        assert!(app.grep_results.is_empty() && app.grep_searched.is_none());
    });
}

#[test]
fn a_slow_file_history_opens_later_unless_something_else_was_opened() {
    let repo = started();
    repo.write("a.txt", "one\ntwo\n");
    repo.git(&["commit", "-am", "more"]);
    repo.write("b.txt", "other\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let entries = git::file_history_entries(&repo.root, "HEAD", "a.txt").unwrap();
    assert_eq!(entries.len(), 2);
    let first = entries[1].sha.clone();
    for what in ["wait", "jump", "cancel", "other file", "edit"] {
        let (tx, rx) = std::sync::mpsc::channel();
        with(win, cx, |app| {
            app.file_history_state = None;
            app.file_editor = None;
            app.select_commit(0);
            app.select_file("a.txt".into(), false);
            let (owner, file) = (app.shown_changes(), app.file.clone());
            app.history_rx = Some(PendingHistory { owner, file, jump: None, rx });
            assert!(!app.poll_file_history());
        });
        with(win, cx, |app| match what {
            "jump" => app.jump_to_blame_commit(&first),
            "cancel" => app.open_file_history(),
            "other file" => {
                app.working_tree();
                app.select_file("b.txt".into(), false);
            }
            "edit" => app.open_file_editor("a.txt".into()),
            _ => {}
        });
        let _ = tx.send(Ok(entries.clone()));
        with(win, cx, |app| {
            app.poll_file_history();
            assert!(app.history_rx.is_none(), "{what}");
            let shown = app.file_history_state.as_ref().map(|history| history.selected_idx);
            let expected = match what {
                "wait" => Some(0),
                "jump" => Some(1),
                _ => None,
            };
            assert_eq!(shown, expected, "{what}");
        });
    }
}

#[test]
fn settings_stay_beside_the_source_only_for_a_program_in_its_build_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let program = |folder: &str| {
        let path = root.join(folder).join("GitScylla.app/Contents/MacOS/GitScylla");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        path
    };
    std::fs::create_dir(root.join("app")).unwrap();
    std::fs::write(root.join("app/Cargo.toml"), "[package]\nname = \"GitScylla\"\n").unwrap();
    assert_eq!(source_dir_of(&program("app/target/release")), Some(root.join("app")));
    assert_eq!(source_dir_of(&program("Applications")), None);
    // Another project's build folder is not ours to write to.
    std::fs::create_dir(root.join("other")).unwrap();
    std::fs::write(root.join("other/Cargo.toml"), "[package]\nname = \"other\"\n").unwrap();
    assert_eq!(source_dir_of(&program("other/target/release")), None);
    assert_eq!(source_dir_of(&root.join("app/target/missing")), None);
}
