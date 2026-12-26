//! Clicks real buttons and menu items in off-screen windows and checks the result, mostly in Git itself.
//! Items that open a browser, editor or file manager are left out on purpose.

use super::state_tests::Fixture;
use super::window_tests::{busy_repo, is_open, keys, open, settle, started, type_text, with, Win};
use crate::*;
use git::ops_tests::commit_file;
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};

pub(super) fn bounds(win: Win, cx: &mut TestAppContext, id: &str) -> Option<Bounds<gpui::Pixels>> {
    // The lookup only takes static text.
    VisualTestContext::from_window(win.into(), cx).debug_bounds(Box::leak(id.to_string().into_boxed_str()))
}

fn press(win: Win, cx: &mut TestAppContext, id: &str, button: MouseButton, modifiers: Modifiers) {
    with(win, cx, |_| {}); // A zoom change needs one more frame before everything is in place.
    let center = bounds(win, cx, id).unwrap_or_else(|| panic!("{id} is not on screen")).center();
    let mut window = VisualTestContext::from_window(win.into(), cx);
    window.simulate_mouse_move(center, None, modifiers);
    window.simulate_mouse_down(center, button, modifiers);
    window.simulate_mouse_up(center, button, modifiers);
    if is_open(win, cx) {
        settle(win, cx);
    }
}

pub(super) fn click(win: Win, cx: &mut TestAppContext, id: &str) {
    press(win, cx, id, MouseButton::Left, Modifiers::default());
}

/// Finds a numbered element, such as the first hunk button.
fn numbered(win: Win, cx: &mut TestAppContext, prefix: &str) -> String {
    (0..200).map(|n| format!("{prefix}-{n}")).find(|id| bounds(win, cx, id).is_some()).unwrap_or_else(|| panic!("no {prefix} on screen"))
}

fn assert_ok(win: Win, cx: &mut TestAppContext, what: &str) {
    with(win, cx, |app| assert!(!app.error, "{what}: {}", app.notice));
}

pub(super) fn dialog(win: Win, cx: &mut TestAppContext) -> (String, String, String) {
    with(win, cx, |app| {
        let dialog = app.dialog.as_ref().unwrap_or_else(|| panic!("no dialog: {}", app.notice));
        (dialog.kind.clone(), dialog.value.clone(), dialog.extra.clone())
    })
}

fn clipboard(cx: &TestAppContext) -> String {
    cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default()
}

/// Opens a sidebar menu and clicks one item.
fn ref_menu(win: Win, cx: &mut TestAppContext, kind: &'static str, value: &str, item: &str) {
    with(win, cx, |app| {
        app.error = false;
        app.dialog = None;
        app.ref_menu = Some(RefContextMenu { kind, value: value.into(), x: 300., y: 60. });
    });
    cx.run_until_parked();
    click(win, cx, &format!("menu:{item}"));
    with(win, cx, |app| assert!(app.ref_menu.is_none(), "{item} must close its menu"));
}

/// `main` and `topic` (one commit ahead), both pushed to a bare `origin`.
pub(super) fn with_origin() -> (Fixture, tempfile::TempDir) {
    let repo = started();
    let bare = tempfile::tempdir().unwrap();
    git::run(&bare.path().to_string_lossy(), &["init", "--bare", "-b", "main"]).unwrap();
    repo.git(&["remote", "add", "origin", &bare.path().to_string_lossy()]);
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "topic.txt", "topic\n", "topic work");
    repo.git(&["switch", "main"]);
    repo.git(&["push", "-u", "origin", "main", "topic"]);
    (repo, bare)
}

#[test]
fn branch_menu_items_act_on_the_chosen_branch() {
    let (repo, _bare) = with_origin();
    let tip = repo.git(&["rev-parse", "topic"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let run = |cx: &mut TestAppContext, item: &str| ref_menu(win, cx, "Branch actions", "topic", item);

    run(cx, "Copy branch name");
    assert_eq!(clipboard(cx), "topic");
    run(cx, "Solo branch");
    with(win, cx, |app| assert_eq!(app.solo_branch.as_ref().unwrap().0, "topic"));
    run(cx, "Stop soloing");
    run(cx, "Pin branch to left");
    with(win, cx, |app| assert!(app.solo_branch.is_none() && app.pinned_branch.is_some()));
    run(cx, "Unpin branch from left");
    run(cx, "Hide branch");
    with(win, cx, |app| assert!(app.pinned_branch.is_none() && app.hidden_branches.contains_key("topic")));
    run(cx, "Unhide branch");
    with(win, cx, |app| assert!(app.hidden_branches.is_empty()));
    run(cx, "Compare against current branch");
    with(win, cx, |app| assert_eq!(app.commit_files, ["topic.txt"]));

    for (item, expected) in [
        ("Rename branch", ("Rename branch", "topic", "topic")),
        ("Create branch here", ("Create branch at commit", "", "refs/heads/topic")),
    ] {
        run(cx, item);
        let (kind, value, extra) = dialog(win, cx);
        assert_eq!((kind.as_str(), value.as_str(), extra.as_str()), expected, "{item}");
    }
    // The last dialog is still open: finish it with the mouse.
    type_text(win, cx, "copy");
    click(win, cx, "confirm");
    assert_ok(win, cx, "create branch");
    assert_eq!(repo.git(&["branch", "--show-current"]), "copy");
    assert_eq!(repo.git(&["rev-parse", "copy"]), tip);

    ref_menu(win, cx, "Branch actions", "main", "Checkout branch");
    assert_eq!(repo.git(&["branch", "--show-current"]), "main");
    run(cx, "Unset upstream");
    assert!(git::run(&repo.root, &["rev-parse", "topic@{u}"]).is_err());
    run(cx, "Fast-forward current branch");
    assert_ok(win, cx, "fast-forward");
    assert_eq!(repo.git(&["rev-parse", "main"]), tip);
    run(cx, "Delete branch");
    click(win, cx, "cancel");
    assert!(repo.git(&["branch"]).contains("topic"), "Cancel must not delete");
    run(cx, "Delete branch");
    click(win, cx, "confirm");
    assert_ok(win, cx, "delete branch");
    assert!(!repo.git(&["branch"]).contains("topic"));

    // The current branch cannot be merged into itself or deleted.
    with(win, cx, |app| app.ref_menu = Some(RefContextMenu { kind: "Branch actions", value: "main".into(), x: 300., y: 60. }));
    cx.run_until_parked();
    assert!(bounds(win, cx, "menu:Push").is_some());
    for item in ["Checkout branch", "Merge branch", "Delete branch", "Force delete branch"] {
        assert!(bounds(win, cx, &format!("menu:{item}")).is_none(), "{item}");
    }
}

#[test]
fn remote_and_tag_menu_items_reach_the_remote() {
    let (repo, bare) = with_origin();
    let bare_root = bare.path().to_string_lossy().into_owned();
    let on_remote = |reference: &str| git::run(&bare_root, &["rev-parse", "--verify", reference]).is_ok();
    repo.git(&["branch", "-D", "topic"]);
    repo.git(&["tag", "v1"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let branch = |cx: &mut TestAppContext, item: &str| ref_menu(win, cx, "Remote branch actions", "origin/topic", item);
    let tag = |cx: &mut TestAppContext, item: &str| ref_menu(win, cx, "Tag actions", "v1", item);

    branch(cx, "Fetch remote");
    assert_ok(win, cx, "fetch");
    branch(cx, "Edit remote URL");
    assert_eq!(dialog(win, cx), ("Edit remote URL".into(), "origin".into(), bare_root.clone()));
    branch(cx, "Create branch here");
    assert_eq!(dialog(win, cx).2, "refs/remotes/origin/topic");
    branch(cx, "Checkout remote branch");
    assert_ok(win, cx, "checkout remote branch");
    assert_eq!(repo.git(&["rev-parse", "--abbrev-ref", "topic@{u}"]), "origin/topic");
    repo.git(&["switch", "main"]);

    tag(cx, "Copy tag name");
    assert_eq!(clipboard(cx), "v1");
    tag(cx, "Push tag");
    assert_ok(win, cx, "push tag");
    assert!(on_remote("refs/tags/v1"));
    tag(cx, "Create branch from tag");
    assert_eq!(dialog(win, cx).2, "refs/tags/v1");
    tag(cx, "Delete tag from remote");
    click(win, cx, "confirm");
    assert_ok(win, cx, "delete remote tag");
    assert!(!on_remote("refs/tags/v1") && repo.git(&["tag"]) == "v1", "only the remote tag goes");
    tag(cx, "Checkout tag");
    assert_eq!(repo.git(&["branch", "--show-current"]), "");
    repo.git(&["switch", "main"]);
    tag(cx, "Delete tag");
    click(win, cx, "confirm");
    assert!(repo.git(&["tag"]).is_empty());

    branch(cx, "Delete remote branch");
    click(win, cx, "confirm");
    assert_ok(win, cx, "delete remote branch");
    assert!(!on_remote("refs/heads/topic") && on_remote("refs/heads/main"));

    // Links are built from the remote's address, and a local folder has none.
    ref_menu(win, cx, "Remote branch actions", "origin/main", "Copy link to branch on remote");
    with(win, cx, |app| assert!(app.error && app.notice.contains("Could not build web link"), "{}", app.notice));
    repo.git(&["remote", "set-url", "origin", "git@example.com:team/web.git"]);
    ref_menu(win, cx, "Remote branch actions", "origin/main", "Copy link to branch on remote");
    assert!(clipboard(cx).starts_with("https://example.com/team/web/") && clipboard(cx).ends_with("main"), "{}", clipboard(cx));
    ref_menu(win, cx, "Remote actions", "origin", "Remove remote");
    click(win, cx, "confirm");
    assert!(repo.git(&["remote"]).is_empty());
}

#[test]
fn stash_and_section_menu_items_work() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    repo.write("a.txt", "changed\n");
    let win = open(cx, &[&repo.root]);
    let run = |cx: &mut TestAppContext, kind: &'static str, item: &str| ref_menu(win, cx, kind, "stash@{0}", item);
    run(cx, "WIP actions", "Stage all changes");
    assert_eq!(repo.git(&["status", "--porcelain"]), "M  a.txt");
    run(cx, "WIP actions", "Unstage all changes");
    assert_eq!(repo.git(&["diff", "--name-only"]), "a.txt");
    run(cx, "WIP actions", "Stash all changes");
    type_text(win, cx, "my work");
    click(win, cx, "confirm");
    assert_ok(win, cx, "stash");
    assert_eq!(repo.read("a.txt"), "one\n");

    run(cx, "Stash actions", "Inspect stash");
    with(win, cx, |app| assert!(app.selected_stash.is_some() && app.commit_files == ["a.txt"]));
    run(cx, "Stash actions", "Edit stash message");
    assert_eq!(dialog(win, cx), ("Edit stash message".into(), "On main: my work".into(), "stash@{0}".into()));
    // The field is ready for typing, with the cursor after the current message.
    type_text(win, cx, "!");
    click(win, cx, "confirm");
    assert!(repo.git(&["stash", "list"]).ends_with("my work!"));
    run(cx, "Stash actions", "Apply stash");
    assert_ok(win, cx, "apply");
    assert_eq!(repo.read("a.txt"), "changed\n");
    run(cx, "WIP actions", "Discard all changes");
    click(win, cx, "confirm");
    assert_eq!(repo.read("a.txt"), "one\n");
    run(cx, "Stash actions", "Create branch from stash");
    type_text(win, cx, "from-stash");
    click(win, cx, "confirm");
    assert_ok(win, cx, "stash branch");
    assert_eq!((repo.git(&["branch", "--show-current"]).as_str(), repo.read("a.txt").as_str()), ("from-stash", "changed\n"));
    assert!(repo.git(&["stash", "list"]).is_empty());

    run(cx, "Local section actions", "Hide all local branches");
    with(win, cx, |app| assert_eq!(app.hidden_branches.len(), 2));
    run(cx, "Local section actions", "Show all local branches");
    run(cx, "Tags section actions", "Hide all tags in graph");
    run(cx, "Stashes section actions", "Hide all stashes in graph");
    with(win, cx, |app| assert!(app.hidden_branches.is_empty() && app.hide_tags_in_graph && app.hide_stashes_in_graph));
    run(cx, "Tags section actions", "Show all tags in graph");
    run(cx, "Stashes section actions", "Show all stashes in graph");
    with(win, cx, |app| assert!(!app.hide_tags_in_graph && !app.hide_stashes_in_graph));
    for (kind, item, opens) in [
        ("Local section actions", "Create branch", "Create branch"),
        ("Remote section actions", "Add remote", "Add remote"),
        ("Tags section actions", "Create tag", "Create tag"),
        ("Tags section actions", "Push all tags", "Push all tags"),
        ("Stashes section actions", "Save stash", "Save stash"),
        ("Submodules section actions", "Add submodule", "Add submodule"),
        ("Worktrees section actions", "Add worktree", "Add worktree"),
    ] {
        run(cx, kind, item);
        assert_eq!(dialog(win, cx).0, opens, "{item}");
    }

    let place = tempfile::tempdir().unwrap();
    let worktree = place.path().canonicalize().unwrap().join("tree").to_string_lossy().into_owned();
    repo.git(&["worktree", "add", &worktree, "main"]);
    with(win, cx, |app| app.repo = git::load(&app.repo.root).unwrap());
    ref_menu(win, cx, "Worktree actions", &worktree, "Remove worktree");
    click(win, cx, "confirm");
    assert_ok(win, cx, "remove worktree");
    assert!(!std::path::Path::new(&worktree).exists());
}

#[test]
fn file_menu_items_act_on_the_chosen_file() {
    let repo = started();
    commit_file(&repo.root, "a.txt", "two\n", "two");
    repo.write("a.txt", "three\n");
    std::fs::create_dir(repo.dir.path().join("logs")).unwrap();
    for name in ["logs/x.log", "logs/y.log", "one.tmp", "two.tmp", "junk[1].txt"] {
        repo.write(name, "x\n");
    }
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let menu = |cx: &mut TestAppContext, path: &str, staged: bool, untracked: bool, commit: Option<String>, item: &str| {
        with(win, cx, |app| {
            app.error = false;
            app.file_menu = Some(FileContextMenu { path: path.into(), staged, untracked, commit_sha: commit, x: 300., y: 60. });
        });
        cx.run_until_parked();
        click(win, cx, item);
        assert_ok(win, cx, item);
        with(win, cx, |app| assert!(app.file_menu.is_none()));
    };
    menu(cx, "a.txt", false, false, None, "fctx-diff");
    with(win, cx, |app| assert!(app.file == "a.txt" && app.diff.contains("+three")));
    menu(cx, "a.txt", false, false, None, "fctx-view");
    with(win, cx, |app| assert!(app.file_view));
    menu(cx, "a.txt", false, false, None, "fctx-hist");
    with(win, cx, |app| assert_eq!(app.file_history_state.as_ref().unwrap().entries.len(), 2));
    menu(cx, "a.txt", false, false, None, "fctx-blame");
    with(win, cx, |app| assert!(app.blame_lines.as_ref().unwrap().is_ok()));
    menu(cx, "a.txt", false, false, None, "fctx-edit");
    with(win, cx, |app| {
        assert_eq!(app.file_editor.as_ref().unwrap().text, "three\n");
        app.close_file_editor();
    });
    menu(cx, "a.txt", false, false, None, "fctx-copy");
    assert!(clipboard(cx).ends_with("/a.txt") && std::path::Path::new(&clipboard(cx)).exists());

    menu(cx, "a.txt", false, false, None, "fctx-stage");
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "a.txt");
    menu(cx, "a.txt", true, false, None, "fctx-stage");
    assert!(repo.git(&["diff", "--cached", "--name-only"]).is_empty());
    menu(cx, "a.txt", false, false, None, "fctx-discard");
    click(win, cx, "confirm");
    assert_eq!(repo.read("a.txt"), "two\n");
    let first = repo.git(&["rev-parse", "HEAD~1"]);
    menu(cx, "a.txt", false, false, Some(first), "fctx-restore");
    click(win, cx, "confirm");
    assert_eq!(repo.read("a.txt"), "one\n");

    // A name with special characters ignores that file only.
    repo.write("junk1.txt", "x\n");
    menu(cx, "junk[1].txt", false, true, None, "fctx-ign-file");
    menu(cx, "logs/x.log", false, true, None, "fctx-ign-dir");
    menu(cx, "one.tmp", false, true, None, "fctx-ign-ext");
    let untracked = repo.git(&["ls-files", "--others", "--exclude-standard"]);
    assert_eq!(untracked.lines().collect::<Vec<_>>(), [".gitignore", "junk1.txt"]);
    menu(cx, "junk1.txt", false, true, None, "fctx-discard");
    click(win, cx, "confirm");
    assert!(!repo.dir.path().join("junk1.txt").exists() && repo.dir.path().join("junk[1].txt").exists());
}

#[test]
fn commit_menu_items_act_on_the_clicked_commit() {
    let repo = started();
    let second = commit_file(&repo.root, "b.txt", "b\n", "second");
    commit_file(&repo.root, "c.txt", "c\n", "third");
    repo.git(&["remote", "add", "origin", "https://example.com/team/web.git"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let menu = |cx: &mut TestAppContext, row: usize, item: &str| {
        with(win, cx, |app| {
            app.dialog = None;
            app.working_tree();
        });
        cx.run_until_parked();
        press(win, cx, &format!("commit-{row}"), MouseButton::Right, Modifiers::default());
        with(win, cx, |app| {
            let menu = app.commit_menu.as_mut().expect("a right click opens the menu");
            assert_eq!(menu.commit_index, row);
            menu.y = 40.;
        });
        cx.run_until_parked();
        click(win, cx, item);
        assert_ok(win, cx, item);
    };
    menu(cx, 1, "ctx-copy-sha");
    assert_eq!(clipboard(cx), second);
    menu(cx, 1, "ctx-copy-msg");
    assert_eq!(clipboard(cx), "second");
    menu(cx, 1, "ctx-copy-link");
    assert!(clipboard(cx).starts_with("https://example.com/team/web/") && clipboard(cx).ends_with(&second));
    for (item, kind) in [
        ("ctx-checkout", "Checkout commit"), ("ctx-cherry", "Cherry-pick commit"), ("ctx-rebase", "Rebase onto branch"),
        ("ctx-revert", "Revert commit"), ("ctx-drop", "Drop commit"),
    ] {
        menu(cx, 1, item);
        let (opened, value, _) = dialog(win, cx);
        assert_eq!((opened.as_str(), &value), (kind, &second), "{item}");
    }
    menu(cx, 1, "ctx-branch");
    assert_eq!(dialog(win, cx).2, second);
    menu(cx, 1, "ctx-worktree");
    with(win, cx, |app| assert_eq!(app.dialog.as_ref().unwrap().worktree.as_ref().unwrap().start, second));
    menu(cx, 1, "ctx-go-parent");
    with(win, cx, |app| assert_eq!(app.selected, Some(2)));
    menu(cx, 1, "ctx-cmp-wd");
    with(win, cx, |app| {
        let report = &app.dialog.as_ref().unwrap().value;
        assert!(report.contains("c.txt") && !report.contains("b.txt"), "{report}");
    });
    menu(cx, 1, "ctx-ann-tag");
    type_text(win, cx, "v2");
    click(win, cx, "confirm");
    assert_ok(win, cx, "tag");
    assert_eq!(repo.git(&["rev-parse", "v2^{commit}"]), second);
    assert_eq!(repo.git(&["cat-file", "-t", "v2"]), "tag");

    // Saving a patch asks for a place, and cancelling saves nothing.
    let dir = tempfile::tempdir().unwrap();
    let patch = dir.path().join("second.patch");
    menu(cx, 1, "ctx-patch");
    cx.simulate_new_path_selection(|_| None);
    settle(win, cx);
    assert!(!patch.exists());
    menu(cx, 1, "ctx-patch");
    cx.simulate_new_path_selection(|_| Some(patch.clone()));
    settle(win, cx);
    assert!(std::fs::read_to_string(&patch).unwrap().contains("+b"));

    menu(cx, 1, "ctx-reset-toggle");
    click(win, cx, "ctx-reset-hard");
    assert_eq!(dialog(win, cx).0, "Reset Hard");
    click(win, cx, "confirm");
    assert_ok(win, cx, "reset");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), second);
    menu(cx, 0, "ctx-edit-msg");
    with(win, cx, |app| assert!(app.summary == "second" && app.draft_before_amend.is_some()));
}

#[test]
fn clicking_commits_and_tabs_selects_them() {
    let repos = [started(), started(), started()];
    commit_file(&repos[0].root, "b.txt", "b\n", "second");
    let roots: Vec<&str> = repos.iter().map(|repo| repo.root.as_str()).collect();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &roots);
    click(win, cx, "commit-1");
    with(win, cx, |app| assert_eq!((app.selected, app.commit_files.clone()), (Some(1), vec!["a.txt".to_string()])));
    press(win, cx, "commit-0", MouseButton::Left, Modifiers { control: true, ..Default::default() });
    with(win, cx, |app| assert_eq!((app.selected, app.compare_commit), (Some(1), Some(0))));
    click(win, cx, "clear-compare");
    with(win, cx, |app| assert_eq!(app.compare_commit, None));
    click(win, cx, "copy-id");
    assert_eq!(clipboard(cx), repos[0].git(&["rev-parse", "HEAD~1"]));

    let tab = |cx: &mut TestAppContext, path: &str, item: &str| {
        with(win, cx, |app| app.tab_menu = Some(TabContextMenu { path: path.into(), x: 300., y: 60. }));
        cx.run_until_parked();
        click(win, cx, item);
        assert_ok(win, cx, item);
    };
    let tabs = |cx: &mut TestAppContext| with(win, cx, |app| app.session.open_tabs.clone());
    tab(cx, roots[1], "tctx-copy");
    assert_eq!(clipboard(cx), roots[1]);
    tab(cx, roots[1], "tctx-fav");
    with(win, cx, |app| assert_eq!(app.session.favorites, [roots[1]]));
    tab(cx, roots[1], "tctx-fav");
    with(win, cx, |app| assert!(app.session.favorites.is_empty()));
    tab(cx, roots[1], "tctx-close-right");
    assert_eq!(tabs(cx), roots[..2]);
    tab(cx, roots[0], "tctx-reopen");
    assert_eq!(tabs(cx).len(), 3);
    tab(cx, roots[1], "tctx-close");
    assert_eq!(tabs(cx), [roots[0], roots[2]]);
    tab(cx, roots[2], "tctx-close-others");
    assert_eq!(tabs(cx), [roots[2]]);
    with(win, cx, |app| assert_eq!(app.repo.root, roots[2]));
}

#[test]
fn hunks_and_lines_are_staged_and_discarded_with_the_mouse() {
    let repo = Fixture::new();
    let lines = |first: &str, last: &str| format!("{first}\n{}{last}\n", "same\n".repeat(30));
    commit_file(&repo.root, "a.txt", &lines("top", "bottom"), "one");
    repo.write("a.txt", &lines("TOP", "BOTTOM"));
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.session.diff_layout = DiffLayout::Hunks;
        app.select_file("a.txt".into(), false);
    });
    cx.run_until_parked();
    let id = numbered(win, cx, "index-hunk");
    click(win, cx, &id);
    assert_ok(win, cx, "stage hunk");
    let staged = repo.git(&["diff", "--cached"]);
    assert!(staged.contains("+TOP") && !staged.contains("BOTTOM"), "{staged}");
    let id = numbered(win, cx, "discard-hunk");
    click(win, cx, &id);
    click(win, cx, "confirm");
    assert_ok(win, cx, "discard hunk");
    assert_eq!(repo.read("a.txt"), lines("TOP", "bottom"));

    with(win, cx, |app| app.select_file("a.txt".into(), true));
    cx.run_until_parked();
    let id = numbered(win, cx, "index-hunk");
    click(win, cx, &id);
    assert_ok(win, cx, "unstage hunk");
    assert!(repo.git(&["diff", "--cached"]).is_empty());
    assert_eq!(repo.read("a.txt"), lines("TOP", "bottom"));

    with(win, cx, |app| app.select_file("a.txt".into(), false));
    cx.run_until_parked();
    for (id, layout) in [("Split", DiffLayout::Split), ("Inline", DiffLayout::Inline)] {
        click(win, cx, id);
        with(win, cx, |app| assert!(app.session.diff_layout == layout, "{id}"));
    }
    click(win, cx, "file-view");
    with(win, cx, |app| assert!(app.file_view));
    click(win, cx, "diff-view");
    click(win, cx, "blame-toggle");
    with(win, cx, |app| assert!(!app.file_view && app.blame_lines.is_some()));
    click(win, cx, "history-toggle");
    with(win, cx, |app| assert!(app.file_history_state.is_some()));
    click(win, cx, "history-toggle");
    with(win, cx, |app| assert!(app.file_history_state.is_none()));
}

#[test]
fn conflict_buttons_choose_the_right_side() {
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "a.txt", "theirs\n", "theirs");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "a.txt", "ours\n", "ours");
    assert!(git::run(&repo.root, &["merge", "topic"]).is_err());
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.resolve_file("a.txt".into()));
    cx.run_until_parked();
    let text = |cx: &mut TestAppContext| with(win, cx, |app| app.merge.as_ref().unwrap().text.clone());
    for (button, expected) in [
        // Current and Incoming are checkboxes, so choosing both keeps both.
        ("hunk-ours", "ours\n"), ("hunk-theirs", "ours\ntheirs\n"), ("hunk-ours", "theirs\n"),
        ("hunk-both-ba", "theirs\nours\n"), ("hunk-neither", ""), ("hunk-both-ab", "ours\ntheirs\n"),
    ] {
        let id = numbered(win, cx, button);
        click(win, cx, &id);
        assert_eq!(text(cx), expected, "{button}");
    }
    for (button, expected) in [("merge-all-ours", "ours\n"), ("merge-all-theirs", "theirs\n"), ("merge-all-both", "ours\ntheirs\n")] {
        click(win, cx, button);
        assert_eq!(text(cx), expected, "{button}");
    }
    click(win, cx, "merge-reset");
    assert!(text(cx).contains("<<<<<<<"));
    // An unresolved file is not marked as resolved.
    click(win, cx, "save-merge");
    assert!(repo.git(&["status", "--porcelain"]).starts_with("UU"));
    click(win, cx, "merge-all-theirs");
    click(win, cx, "save-merge");
    assert_ok(win, cx, "save merge");
    assert_eq!((repo.read("a.txt").as_str(), repo.git(&["status", "--porcelain"]).as_str()), ("theirs\n", "M  a.txt"));
    click(win, cx, "abort-operation");
    click(win, cx, "confirm");
    assert_eq!(repo.read("a.txt"), "ours\n");
}

#[test]
fn staging_and_committing_with_the_mouse() {
    let repo = started();
    repo.write("a.txt", "two\n");
    repo.write("new.txt", "new\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    click(win, cx, "stage-group-0");
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]).lines().count(), 2);
    click(win, cx, "stage-group-1");
    assert!(repo.git(&["diff", "--cached", "--name-only"]).is_empty());
    // With nothing staged this button stages the changes instead of committing.
    click(win, cx, "commit-submit");
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]), "1");
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]).lines().count(), 2);
    click(win, cx, "commit-submit");
    assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]), "1", "a commit needs a message");
    with(win, cx, |app| {
        app.editing = Some(Field::Summary);
        (app.cursor, app.selection_anchor) = (0, 0);
    });
    type_text(win, cx, "Second");
    click(win, cx, "commit-submit");
    assert_ok(win, cx, "commit");
    assert_eq!(repo.git(&["log", "--format=%s"]), "Second\none");
    repo.write("a.txt", "three\n");
    with(win, cx, |app| app.start("Refresh", app.repo.root.clone(), Vec::new(), true));
    settle(win, cx);
    click(win, cx, "discard-all");
    click(win, cx, "dialog-close-x");
    assert_eq!(repo.read("a.txt"), "three\n");
    click(win, cx, "discard-all");
    click(win, cx, "confirm");
    assert_eq!(repo.read("a.txt"), "two\n");
}

#[test]
fn the_menu_bar_works_and_quitting_protects_drafts() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    cx.update(menu::install);
    let win = open(cx, &[&repo.root]);
    let is = |cx: &mut TestAppContext, what: &str, check: fn(&App) -> bool| {
        cx.run_until_parked();
        with(win, cx, |app| assert!(check(app), "{what}"));
    };
    cx.dispatch_action(win.into(), menu::Preferences);
    is(cx, "preferences", |app| app.settings);
    cx.dispatch_action(win.into(), menu::ShowCommitGraph);
    is(cx, "graph", |app| !app.settings && app.tab == "Graph");
    cx.dispatch_action(win.into(), menu::ShowLaunchpad);
    is(cx, "launchpad", |app| app.tab == "Launchpad");
    cx.dispatch_action(win.into(), menu::ShowRepositoryManagement);
    is(cx, "repositories", |app| app.tab == "Repository Management");
    cx.dispatch_action(win.into(), menu::CommandPalette);
    is(cx, "palette", |app| app.palette_open);
    // The menu bar must not act behind an open dialog.
    cx.dispatch_action(win.into(), menu::ShowLaunchpad);
    is(cx, "behind the palette", |app| app.palette_open && app.tab == "Repository Management");
    keys(win, cx, "escape");
    cx.dispatch_action(win.into(), menu::CloneRepository);
    is(cx, "clone", |app| app.dialog.as_ref().is_some_and(|dialog| dialog.kind == "Clone repository"));
    keys(win, cx, "escape");
    commit_file(&repo.root, "b.txt", "b\n", "outside");
    cx.dispatch_action(win.into(), menu::RefreshRepository);
    settle(win, cx);
    is(cx, "refresh", |app| app.repo.commits.len() == 2);

    cx.dispatch_action(win.into(), menu::Quit);
    is(cx, "nothing to protect", |app| app.dialog.is_none());
    with(win, cx, |app| {
        app.open_file_editor("a.txt".into());
        app.editing = Some(Field::FileEditor);
    });
    type_text(win, cx, "x");
    cx.dispatch_action(win.into(), menu::Quit);
    is(cx, "draft", |app| app.dialog.as_ref().is_some_and(|dialog| dialog.kind == "Discard unsaved edits"));
    assert!(is_open(win, cx));
}

#[test]
fn status_bar_and_preferences_controls_change_and_keep_settings() {
    let repo = busy_repo();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    click(win, cx, "status-zoom-in");
    with(win, cx, |app| assert!(app.session.preferences.zoom_percent > 100));
    click(win, cx, "status-zoom");
    click(win, cx, "status-zoom-out");
    with(win, cx, |app| assert!(app.session.preferences.zoom_percent < 100));
    click(win, cx, "status-zoom");
    with(win, cx, |app| assert_eq!(app.session.preferences.zoom_percent, 100));
    click(win, cx, "status-git-console");
    with(win, cx, |app| assert!(app.terminal_open && app.bottom_tab == BottomTab::GitConsole && app.terminals.is_empty()));
    click(win, cx, "status-git-console");
    click(win, cx, "status-shortcuts");
    with(win, cx, |app| assert!(!app.terminal_open && app.shortcuts_open));
    click(win, cx, "close-shortcuts");
    click(win, cx, "collapse-sidebar");
    with(win, cx, |app| assert!(!app.shortcuts_open && app.sidebar_collapsed));
    click(win, cx, "expand-sidebar");
    click(win, cx, "tree-mode");
    with(win, cx, |app| assert!(!app.sidebar_collapsed && app.tree_view));

    click(win, cx, "preferences");
    let read = |app: &App| {
        let prefs = &app.session.preferences;
        [prefs.show_line_numbers, prefs.syntax_highlighting, prefs.word_wrap, prefs.show_minimap, prefs.auto_prune, prefs.delete_orig_files, prefs.lazy_load_commits, prefs.remember_tabs]
    };
    for (section, ids) in [
        ("Editor", &["pref-line-nums", "pref-syntax-hl", "pref-word-wrap", "pref-minimap"][..]),
        ("General", &["pref-auto-prune", "pref-delete-orig", "pref-lazy-load", "pref-remember-tabs"][..]),
    ] {
        with(win, cx, |app| app.prefs_section = section);
        // Tall enough to show the whole page.
        cx.simulate_window_resize(win.into(), size(px(1400.), px(2400.)));
        cx.run_until_parked();
        for id in ids {
            let before = with(win, cx, |app| read(app));
            click(win, cx, id);
            let after = with(win, cx, |app| read(app));
            assert_eq!(before.iter().zip(after).filter(|(a, b)| **a != *b).count(), 1, "{id} changes one setting");
            click(win, cx, id);
            assert_eq!(with(win, cx, |app| read(app)), before, "{id} can be turned back");
        }
    }
    click(win, cx, "confirm-operation-0");
    with(win, cx, |app| assert_eq!(app.session.preferences.skip_confirmations.len(), 1));
    click(win, cx, "exit-prefs");
    with(win, cx, |app| assert!(!app.settings));
}

#[test]
fn git_flow_bisect_config_and_rebase_tools_run() {
    let repo = started();
    let second = commit_file(&repo.root, "b.txt", "b\n", "second");
    commit_file(&repo.root, "c.txt", "c\n", "third");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.gitflow_open = true);
    cx.run_until_parked();
    click(win, cx, "gf-init");
    assert_ok(win, cx, "git flow");
    assert_eq!(repo.git(&["config", "--local", "gitflow.branch.develop"]), "develop");
    assert!(repo.git(&["branch"]).contains("develop"));
    repo.git(&["switch", "main"]);

    let bisect = |cx: &mut TestAppContext, index: usize| {
        with(win, cx, |app| app.bisect_open = true);
        cx.run_until_parked();
        click(win, cx, &format!("bisect-cmd-{index}"));
        assert_ok(win, cx, "bisect");
    };
    bisect(cx, 0);
    with(win, cx, |app| assert!(app.repo.is_bisecting));
    bisect(cx, 4);
    with(win, cx, |app| assert!(!app.repo.is_bisecting));

    with(win, cx, |app| {
        app.open_git_config();
        app.config_key_input = "demo.name".into();
        app.config_val_input = "Ünï code".into();
    });
    cx.run_until_parked();
    click(win, cx, "set-gitconfig");
    assert_ok(win, cx, "config");
    assert_eq!(repo.git(&["config", "--local", "demo.name"]), "Ünï code");
    click(win, cx, "close-gitconfig");

    let base = repo.git(&["rev-parse", "HEAD~2"]);
    with(win, cx, |app| app.open_interactive_rebase(&base));
    cx.run_until_parked();
    click(win, cx, "cancel-irebase");
    assert_eq!(repo.git(&["rev-parse", "HEAD~1"]), second, "Cancel rewrites nothing");
    with(win, cx, |app| assert!(app.interactive_rebase.is_none()));
}

#[test]
fn remaining_dialogs_run_their_git_command() {
    let (repo, bare) = with_origin();
    let first = repo.git(&["rev-parse", "HEAD"]);
    commit_file(&repo.root, "a.txt", "two\n", "two");
    repo.git(&["tag", "v1"]);
    repo.git(&["tag", "v2"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let confirm = |cx: &mut TestAppContext, kind: &str, value: &str, extra: &str| {
        with(win, cx, |app| {
            app.error = false;
            app.dialog(kind, value);
            app.dialog.as_mut().unwrap().extra = extra.into();
        });
        cx.run_until_parked();
        click(win, cx, "confirm");
    };
    confirm(cx, "Restore file version", "a.txt", &first);
    assert_ok(win, cx, "restore");
    assert_eq!(repo.read("a.txt"), "one\n");
    repo.git(&["reset", "--hard"]);
    confirm(cx, "Push all tags", "Push all local tags to the remote repository?", "");
    assert_ok(win, cx, "push tags");
    assert_eq!(git::run(&bare.path().to_string_lossy(), &["tag"]).unwrap().lines().count(), 2);
    confirm(cx, "Checkout commit", &first, "");
    assert_ok(win, cx, "checkout commit");
    assert_eq!((repo.git(&["rev-parse", "HEAD"]), repo.git(&["branch", "--show-current"])), (first, String::new()));
    confirm(cx, "Checkout branch", "main", "");
    assert_eq!(repo.git(&["branch", "--show-current"]), "main");
    confirm(cx, "Rebase onto branch", "topic", "");
    assert_ok(win, cx, "rebase");
    assert_eq!(repo.git(&["log", "--format=%s"]), "two\ntopic work\none");

    // Values that look like options are refused.
    for (kind, extra) in [("Create tag", ""), ("Create branch at commit", "HEAD"), ("Create branch from stash", "stash@{0}"), ("Drop stash", ""), ("Add submodule", "lib")] {
        confirm(cx, kind, "--force", extra);
        // The app itself refuses, before Git runs. Dropping a stash that cannot be read has a disabled button.
        with(win, cx, |app| match kind {
            "Drop stash" => assert!(app.dialog.is_some()),
            _ => assert!(app.error && app.notice.contains("start with '-'"), "{kind}: {}", app.notice),
        });
    }
    assert_eq!(repo.git(&["for-each-ref", "refs/heads", "refs/tags"]).lines().count(), 4);
    // A confirmation belongs to the repository it was opened for.
    let other = started();
    with(win, cx, |app| app.dialog("Delete tag", "v1"));
    with(win, cx, |app| app.repo.root = other.root.clone());
    with(win, cx, App::confirm_dialog);
    with(win, cx, |app| assert!(app.error && app.notice.contains("active repository changed")));
    assert!(repo.git(&["tag"]).contains("v1"));
}

#[test]
fn a_tag_goes_on_the_commit_it_was_opened_for() {
    let repo = started();
    let chosen = repo.git(&["rev-parse", "HEAD"]);
    let head = commit_file(&repo.root, "b.txt", "b\n", "b");
    repo.git(&["switch", "-c", "gone", &chosen]);
    let doomed = commit_file(&repo.root, "c.txt", "c\n", "doomed");
    repo.git(&["switch", "main"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let select = |app: &mut App, id: &str| {
        let index = app.repo.commits.iter().position(|commit| commit.id == id).unwrap();
        app.select_commit(index);
    };
    let tag = |cx: &mut TestAppContext, id: &str, name: &str, message: &str, meanwhile: &dyn Fn(&mut App)| {
        with(win, cx, |app| {
            select(app, id);
            app.dialog("Create tag at commit", "");
            meanwhile(app);
        });
        settle(win, cx);
        with(win, cx, |app| {
            let dialog = app.dialog.as_mut().unwrap();
            (dialog.value, dialog.extra) = (name.into(), message.into());
            app.confirm_dialog();
        });
        settle(win, cx);
    };
    tag(cx, &chosen, "plain", "", &|_| {});
    assert_ok(win, cx, "plain tag");
    // Selecting something else does not move the open dialog.
    tag(cx, &chosen, "noted", "a note", &|app| select(app, &head));
    assert_ok(win, cx, "annotated tag");
    assert_eq!(repo.git(&["rev-parse", "plain", "noted^{}"]), format!("{chosen}\n{chosen}"));
    assert_eq!(repo.git(&["tag", "-l", "--format=%(contents)", "noted"]), "a note");
    // The commit disappears from the graph while the dialog is open.
    tag(cx, &doomed, "late", "", &|app| {
        git::run(&app.repo.root, &["branch", "-D", "gone"]).unwrap();
        app.start("Refresh", app.repo.root.clone(), vec![], true);
    });
    assert_eq!(repo.git(&["rev-parse", "late"]), doomed, "never on HEAD instead");
}

#[test]
fn confirmations_notice_changes_made_meanwhile() {
    let (repo, bare) = with_origin();
    let topic = repo.git(&["rev-parse", "topic"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let refused = |cx: &mut TestAppContext, reason: &str| {
        with(win, cx, |app| {
            assert!(app.error && app.notice.contains(reason), "{}", app.notice);
            app.error = false;
        });
    };
    // Each confirmation is opened, the repository changes, and then it is accepted.
    let cases: [(&str, &str, &[&str], &str); 5] = [
        ("Cherry-pick commit", &topic, &["commit", "--allow-empty", "-m", "new"], "branch or commit changed"),
        ("Revert commit", "HEAD", &["switch", "-c", "elsewhere"], "branch or commit changed"),
        ("Delete branch", "topic", &["branch", "-f", "topic", "main"], "changed"),
        ("Force delete branch", "topic", &["branch", "-f", "topic", &topic], "changed"),
        ("Delete remote branch", "origin/topic", &["update-ref", "refs/remotes/origin/topic", "main"], "changed"),
    ];
    for (kind, value, change, reason) in cases {
        with(win, cx, |app| app.dialog(kind, value));
        repo.git(change);
        let before = repo.git(&["for-each-ref"]);
        with(win, cx, App::confirm_dialog);
        settle(win, cx);
        refused(cx, reason);
        assert_eq!(repo.git(&["for-each-ref"]), before, "{kind}");
    }
    assert_eq!(git::head_of_ref(&bare.path().to_string_lossy(), "refs/heads/topic"), Some(topic));
}

#[test]
fn a_rejected_push_can_be_forced_to_the_same_branch_after_review() {
    let (repo, bare) = with_origin();
    let remote = bare.path().to_string_lossy().into_owned();
    repo.git(&["switch", "topic"]);
    repo.git(&["branch", "--set-upstream-to=origin/topic"]);
    let old = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["commit", "--amend", "-m", "rewritten"]);
    let new = repo.git(&["rev-parse", "HEAD"]);
    let main = repo.git(&["rev-parse", "main"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let push = |cx: &mut TestAppContext| {
        with(win, cx, App::push_current_branch);
        settle(win, cx);
        with(win, cx, |app| assert!(matches!(app.toolbar_prompt, Some(ToolbarPrompt::PushRejected { .. })), "{}", app.notice));
    };
    push(cx);
    click(win, cx, "push-rejected-cancel");
    with(win, cx, |app| assert!(app.toolbar_prompt.is_none() && app.dialog.is_none()));
    push(cx);
    click(win, cx, "push-rejected-force");
    assert_eq!(dialog(win, cx).0, "Review force push");
    assert_eq!(git::head_of_ref(&remote, "refs/heads/topic"), Some(old));
    with(win, cx, App::confirm_dialog);
    settle(win, cx);
    assert_ok(win, cx, "force push");
    assert_eq!(git::head_of_ref(&remote, "refs/heads/topic"), Some(new));
    assert_eq!(git::head_of_ref(&remote, "refs/heads/main"), Some(main));
}

#[test]
fn number_settings_are_kept_within_limits() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let cases = [
        (Field::AiTimeout, [("0", 1), ("99999", 3600), ("words", 300), ("45", 45)]),
        (Field::AiMaxTokens, [("1", 256), ("9999999", 131_072), ("-5", 16_384), ("8000", 8000)]),
        (Field::AiMaxPromptChars, [("0", 0), ("5", 4_000), ("words", usize::MAX), ("99999999", 10_000_000)]),
    ];
    with(win, cx, App::open_preferences);
    for (field, inputs) in cases {
        for (typed, expected) in inputs {
            with(win, cx, |app| app.editing = Some(field));
            keys(win, cx, "ctrl-a");
            type_text(win, cx, typed);
            keys(win, cx, "enter");
            with(win, cx, |app| {
                let ai = &app.session.preferences.ai;
                let kept = match field {
                    Field::AiTimeout => ai.timeout_secs as usize,
                    Field::AiMaxTokens => ai.max_tokens as usize,
                    _ => ai.max_diff_size.unwrap_or(usize::MAX), // Auto
                };
                assert_eq!(kept, expected, "{typed}");
                assert!(app.editing.is_none());
            });
        }
    }
    with(win, cx, |app| {
        assert_eq!(app.prefs_ai_timeout_text, "45");
        assert_eq!(app.prefs_ai_max_tokens_text, "8000");
    });
}

#[test]
fn escape_closes_one_thing_at_a_time() {
    let repo = started();
    repo.git(&["branch", "topic"]);
    repo.write("a.txt", "edited\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.activity_open = true;
        app.solo_branch("topic", false);
        app.ref_filter = "top".into();
        app.file_filter = "a".into();
        app.select_file("a.txt".into(), false);
        app.settings = true;
        app.commit_search_open = true;
        app.branch_menu_open = true;
    });
    let open_things = |app: &App| {
        [
            app.branch_menu_open,
            app.commit_search_open,
            app.settings,
            !app.file.is_empty(),
            !app.ref_filter.is_empty(),
            !app.file_filter.is_empty(),
            app.solo_branch.is_some(),
            app.activity_open,
        ]
    };
    for closed in 0..=8 {
        let expected: Vec<bool> = (0..8).map(|n| n >= closed).collect();
        with(win, cx, |app| assert_eq!(open_things(app)[..], expected[..], "after {closed} escapes"));
        keys(win, cx, "escape");
    }
    with(win, cx, |app| assert_eq!(app.repo.root, repo.root));
}

#[test]
fn a_stash_is_saved_with_the_keyboard() {
    let repo = started();
    repo.write("a.txt", "edited\n");
    repo.write("new.txt", "untracked\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    for (untracked, message) in [(false, ""), (true, "with new files")] {
        with(win, cx, |app| {
            app.stash_tab_active = true;
            app.stash_include_untracked = untracked;
            app.editing = Some(Field::StashMessage);
        });
        type_text(win, cx, message);
        keys(win, cx, "ctrl-enter");
        settle(win, cx);
        assert_ok(win, cx, "stash");
        with(win, cx, |app| assert!(app.stash_message.is_empty() && app.editing.is_none()));
        assert_eq!(repo.dir.path().join("new.txt").exists(), !untracked);
        repo.write("a.txt", "edited again\n");
    }
    assert!(repo.git(&["stash", "list"]).lines().next().unwrap().ends_with("with new files"));
    assert_eq!(repo.git(&["stash", "list"]).lines().count(), 2);
    assert_eq!(repo.read("a.txt"), "edited again\n");
}

#[test]
fn the_model_list_scrolls_without_the_page() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, App::open_preferences);
    let list = "ai-api-models-box";
    let wheel = |cx: &mut TestAppContext, lines: f32| {
        with(win, cx, |_| {});
        let position = bounds(win, cx, list).unwrap().center();
        let mut window = VisualTestContext::from_window(win.into(), cx);
        window.simulate_mouse_move(position, None, Modifiers::default());
        window.simulate_event(gpui::ScrollWheelEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(lines))),
            ..Default::default()
        });
        settle(win, cx);
    };
    let place = |cx: &mut TestAppContext| {
        with(win, cx, |_| {});
        let page = bounds(win, cx, list).unwrap().origin.y;
        (page, bounds(win, cx, "ai-model-chip-0").unwrap().origin.y - page)
    };
    with(win, cx, |app| {
        app.prefs_section = "AI";
        app.session.preferences.ai.enabled = true;
        app.session.preferences.ai.model.clear();
        app.ai_fetched_models = (0..200).map(|n| format!("model-number-{n}")).collect();
    });
    assert!(bounds(win, cx, "ai-model-chip-199").is_some(), "every model is in the list");
    let (page, chip) = place(cx);
    wheel(cx, -60.);
    assert_eq!(place(cx), (page, chip - px(60.)));
    // Also at the end of the list.
    wheel(cx, -100_000.);
    wheel(cx, -60.);
    assert_eq!(place(cx).0, page);

    // A list that shows everything does not hold the page.
    with(win, cx, |app| app.ai_fetched_models.truncate(2));
    let (page, _) = place(cx);
    wheel(cx, -40.);
    assert_eq!(place(cx).0, page - px(40.));

    click(win, cx, "ai-model-chip-1");
    with(win, cx, |app| assert_eq!(app.session.preferences.ai.model, "model-number-1"));
}

#[test]
fn a_long_model_list_can_be_filtered() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, App::open_preferences);
    with(win, cx, |app| {
        app.prefs_section = "AI";
        app.session.preferences.ai.enabled = true;
        app.session.preferences.ai.model = "maker/model-7".into();
        app.ai_fetched_models = (0..300).map(|n| format!("maker/model-{n}")).chain(["Claude/Sonnet-5.6".into(), "claude/opus-5.6".into()]).collect();
    });
    let shown = |cx: &mut TestAppContext| with(win, cx, |app| app.filtered_ai_models().into_iter().cloned().collect::<Vec<_>>());
    let model = |cx: &mut TestAppContext| with(win, cx, |app| app.session.preferences.ai.model.clone());
    assert_eq!(shown(cx).len(), 302, "the chosen model does not narrow the list");
    with(win, cx, |app| {
        app.ai_models_scroll.set_offset(gpui::point(px(0.), px(-500.)));
        app.editing = Some(Field::AiModelFilter);
        app.cursor = 0;
        app.selection_anchor = 0;
    });
    type_text(win, cx, "5.6 claude");
    assert_eq!(shown(cx), ["Claude/Sonnet-5.6", "claude/opus-5.6"], "words match in any order and case");
    with(win, cx, |app| assert_eq!(app.ai_models_scroll.offset().y, px(0.), "matches start at the top"));
    assert!(bounds(win, cx, "ai-model-chip-1").is_some() && bounds(win, cx, "ai-model-chip-2").is_none());
    keys(win, cx, "enter");
    assert_eq!(model(cx), "maker/model-7", "two matches are not a choice");
    type_text(win, cx, " son");
    keys(win, cx, "enter");
    assert_eq!(model(cx), "Claude/Sonnet-5.6");
    assert!(with(win, cx, |app| app.editing.is_none()));

    with(win, cx, |app| app.ai_model_filter = "nothing like this".into());
    assert!(bounds(win, cx, "ai-api-models-box").is_none());
    click(win, cx, "ai-model-filter-clear");
    assert_eq!(shown(cx).len(), 302);
    with(win, cx, |app| app.ai_model_filter = "opus".into());
    click(win, cx, "ai-model-chip-0");
    assert_eq!(model(cx), "claude/opus-5.6");
}

#[test]
fn progress_and_suggestions_have_a_button() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let id = with(win, cx, |app| {
        app.toasts.clear();
        app.start_ai_generation("Working");
        app.ai_cancel = Some(flag.clone());
        app.ai_generation_toast.unwrap()
    });
    // The buttons also work above the preferences, where a connection is tested.
    with(win, cx, App::open_preferences);
    click(win, cx, &format!("toast-action-{id}"));
    assert!(flag.load(std::sync::atomic::Ordering::Relaxed));
    with(win, cx, |app| assert!(!app.ai_busy && app.toasts.is_empty()));

    let id = with(win, cx, |app| {
        app.settings = false;
        let toast_id = app.push_toast(ToastVariant::Info, "Ready", "From AI", 60_000);
        let message = AiMessage::Commit("From AI".into(), String::new());
        app.ai_suggestion = Some(AiSuggestion { toast_id, root: app.repo.root.clone(), message });
        toast_id
    });
    click(win, cx, &format!("toast-action-{id}"));
    with(win, cx, |app| assert!(app.summary == "From AI" && app.toasts.is_empty()));
}

#[test]
fn a_problem_with_the_settings_is_shown() {
    let cx = &mut TestAppContext::single();
    let session = |problem: &str| Session { load_problem: Some(problem.into()), ..Default::default() };
    for (detached, shown) in [(false, 1), (true, 0)] {
        let app = cx.new(|cx| App::from_session(cx, session("tab_size was reset"), None, None, detached));
        app.read_with(cx, |app, _| {
            assert_eq!(app.toasts.iter().filter(|toast| toast.content.contains("tab_size")).count(), shown);
            assert!(app.session.load_problem.is_none());
        });
    }
}

#[cfg(unix)]
#[test]
fn only_files_that_can_be_edited_offer_it() {
    let repo = started();
    for name in ["gone.txt", "plain.txt"] {
        commit_file(&repo.root, name, "text\n", name);
    }
    std::fs::remove_file(repo.dir.path().join("gone.txt")).unwrap();
    repo.write("plain.txt", "changed\n");
    std::os::unix::fs::symlink("plain.txt", repo.dir.path().join("link.txt")).unwrap();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    for (path, offered) in [("plain.txt", true), ("gone.txt", false), ("link.txt", false)] {
        with(win, cx, |app| {
            let path = path.into();
            app.file_menu = Some(FileContextMenu { path, staged: false, untracked: false, commit_sha: None, x: 300., y: 60. });
        });
        cx.run_until_parked();
        assert!(bounds(win, cx, "fctx-diff").is_some(), "{path}");
        assert_eq!(bounds(win, cx, "fctx-edit").is_some(), offered, "{path}");
        with(win, cx, |app| {
            app.file_menu = None;
            app.select_file(path.into(), false);
        });
        cx.run_until_parked();
        assert_eq!(bounds(win, cx, "diff-hdr-edit-file").is_some(), offered, "{path}");
    }
}
