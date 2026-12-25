//! Adding and removing worktrees through the real form, menus and confirmations.

use super::mouse_tests::{bounds, click, with_origin};
use super::state_tests::Fixture;
use super::window_tests::{keys, open, settle, type_text, with, Win};
use super::worktree_actions::{worktree_folder_name, WorktreeMode};
use crate::*;
use gpui::TestAppContext;
use std::path::{Path, PathBuf};

/// A repository inside its own folder, so that suggested worktrees are cleaned up with it.
struct Place {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: String,
}

fn place() -> Place {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("app").to_string_lossy().into_owned();
    std::fs::create_dir(&root).unwrap();
    let place = Place { _dir: dir, base, root };
    place.git(&["init", "-b", "main"]);
    place.git(&["config", "user.name", "Test"]);
    place.git(&["config", "user.email", "test@example.com"]);
    std::fs::write(place.base.join("app/a.txt"), "one\n").unwrap();
    place.git(&["add", "."]);
    place.git(&["commit", "-m", "one"]);
    place.git(&["branch", "side"]);
    place
}

impl Place {
    fn git(&self, args: &[&str]) -> String {
        git::run(&self.root, args).unwrap_or_else(|error| panic!("{args:?}: {error}")).trim().to_owned()
    }
    fn path(&self, name: &str) -> String {
        self.base.join(name).to_string_lossy().into_owned()
    }
    /// Adds a worktree with Git itself and shows it in the app.
    fn add(&self, win: Win, cx: &mut TestAppContext, branch: &str) -> String {
        let path = self.path(&format!("trees/{branch}"));
        self.git(&["worktree", "add", "-B", branch, &path]);
        reload(win, cx);
        path
    }
}

fn reload(win: Win, cx: &mut TestAppContext) {
    with(win, cx, |app| app.repo = git::load(&app.repo.root).unwrap());
}

fn show(win: Win, cx: &mut TestAppContext, start: &str) {
    with(win, cx, |app| {
        app.error = false;
        app.open_worktree_form(start);
    });
    with(win, cx, |_| {});
}

fn problem(win: Win, cx: &mut TestAppContext) -> Option<String> {
    with(win, cx, |app| {
        app.sync_worktree_form();
        app.dialog.as_ref().unwrap().worktree.as_ref().unwrap().problem.clone()
    })
}

fn folder(win: Win, cx: &mut TestAppContext) -> String {
    with(win, cx, |app| {
        app.sync_worktree_form();
        app.dialog.as_ref().unwrap().extra.clone()
    })
}

fn set_folder(win: Win, cx: &mut TestAppContext, path: &str) {
    with(win, cx, |app| app.dialog.as_mut().unwrap().extra = path.into());
}

fn branch_of(path: &str) -> String {
    git::run(path, &["branch", "--show-current"]).unwrap().trim().to_owned()
}

fn menu(win: Win, cx: &mut TestAppContext, kind: &'static str, value: &str) {
    with(win, cx, |app| {
        app.dialog = None;
        app.ref_menu = Some(RefContextMenu { kind, value: value.into(), x: 300., y: 60. });
    });
    with(win, cx, |_| {});
}

fn has_item(win: Win, cx: &mut TestAppContext, item: &str) -> bool {
    bounds(win, cx, &format!("menu:{item}")).is_some()
}

#[test]
fn naming_a_branch_is_enough_to_create_and_open_a_worktree() {
    let place = place();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&place.root]);
    show(win, cx, "");
    assert_eq!(problem(win, cx), Some(String::new()), "an unfinished form shows no error");
    assert!(bounds(win, cx, "worktree-problem").is_none());
    type_text(win, cx, "feature/login");
    let expected = place.path("app-worktrees/feature-login");
    assert_eq!(folder(win, cx), expected);
    keys(win, cx, "enter");
    settle(win, cx);
    with(win, cx, |app| {
        assert!(!app.error, "{}", app.notice);
        assert_eq!((app.repo.root.as_str(), app.repo.branch.as_str()), (expected.as_str(), "feature/login"));
        assert_eq!(app.session.open_tabs, [place.root.clone(), expected.clone()]);
        assert!(app.session.worktree_folders.is_empty(), "the usual place needs no note");
    });

    // From inside a worktree, the next one goes beside it and not inside it.
    show(win, cx, "");
    type_text(win, cx, "next");
    assert_eq!(folder(win, cx), place.path("app-worktrees/next"));
    with(win, cx, |app| {
        app.dialog.as_mut().unwrap().worktree.as_mut().unwrap().keep_closed = true;
        app.confirm_dialog();
    });
    settle(win, cx);
    with(win, cx, |app| assert_eq!(app.repo.root, expected, "it stays closed when asked"));
    assert_eq!(branch_of(&place.path("app-worktrees/next")), "next");
}

#[test]
fn the_folder_follows_the_branch_until_it_is_changed_and_is_remembered() {
    let place = place();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&place.root]);
    show(win, cx, "");
    with(win, cx, |app| {
        app.dialog.as_mut().unwrap().value = "one".into();
        app.set_worktree_parent(place.path("elsewhere"));
    });
    assert_eq!(folder(win, cx), place.path("elsewhere/one"));
    set_folder(win, cx, &place.path("mine/custom"));
    with(win, cx, |app| app.dialog.as_mut().unwrap().value = "two".into());
    assert_eq!(folder(win, cx), place.path("mine/custom"), "a folder typed by hand stays");
    with(win, cx, |app| app.set_worktree_parent(place.path("elsewhere")));
    assert_eq!(folder(win, cx), place.path("elsewhere/two"));
    with(win, cx, App::confirm_dialog);
    settle(win, cx);
    with(win, cx, |app| assert_eq!(app.repo.root, place.path("elsewhere/two")));
    show(win, cx, "");
    std::fs::create_dir(place.path("elsewhere/three")).unwrap();
    with(win, cx, |app| app.dialog.as_mut().unwrap().value = "three".into());
    assert_eq!(folder(win, cx), place.path("elsewhere/three-2"), "same place as last time, avoiding what is there");
}

#[test]
fn existing_branches_can_be_searched_and_ones_in_use_can_be_opened() {
    let place = place();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&place.root]);
    let busy = place.add(win, cx, "busy");
    show(win, cx, "refs/heads/side");
    with(win, cx, |app| assert!(app.dialog.as_ref().unwrap().worktree.as_ref().unwrap().mode == WorktreeMode::Existing));
    assert_eq!(problem(win, cx), None);
    with(win, cx, |app| app.choose_worktree_start("refs/heads/busy"));
    assert!(problem(win, cx).unwrap().contains(&busy));
    click(win, cx, "worktree-ref:busy"); // Not a choice, so nothing changes.
    type_text(win, cx, "SID");
    assert!(bounds(win, cx, "worktree-ref:busy").is_none());
    keys(win, cx, "enter");
    assert_eq!(problem(win, cx), None);
    keys(win, cx, "enter");
    settle(win, cx);
    with(win, cx, |app| assert_eq!((app.repo.branch.as_str(), app.error), ("side", false), "{}", app.notice));

    // A branch that is already used offers a new branch from it.
    show(win, cx, "refs/heads/busy");
    with(win, cx, |app| assert!(app.dialog.as_ref().unwrap().worktree.as_ref().unwrap().mode == WorktreeMode::NewBranch));
    click(win, cx, "worktree-existing");
    assert_eq!(problem(win, cx), Some(String::new()), "nothing is chosen, and that is not an error yet");
    click(win, cx, "worktree-new");
    with(win, cx, |app| assert_eq!(app.dialog.as_ref().unwrap().worktree.as_ref().unwrap().start, "refs/heads/side"));
    with(win, cx, |app| app.open_worktree(&busy));
    settle(win, cx);
    with(win, cx, |app| assert_eq!((app.repo.root.as_str(), app.dialog.is_none()), (busy.as_str(), true)));
}

#[test]
fn remote_branches_are_tracked_and_new_branches_are_not() {
    let (repo, _bare): (Fixture, _) = with_origin();
    repo.git(&["branch", "-D", "topic"]);
    let trees = tempfile::tempdir().unwrap();
    let trees = trees.path().canonicalize().unwrap();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    menu(win, cx, "Remote branch actions", "origin/topic");
    click(win, cx, "menu:Create worktree from branch");
    with(win, cx, |app| app.set_worktree_parent(trees.to_string_lossy().into()));
    let path = folder(win, cx);
    assert_eq!(path, trees.join("topic").to_string_lossy());
    with(win, cx, App::confirm_dialog);
    settle(win, cx);
    assert_eq!(git::branch_upstream(&path, "topic"), Some(("origin".into(), "topic".into())));

    show(win, cx, "refs/remotes/origin/topic");
    with(win, cx, |app| {
        assert!(app.dialog.as_ref().unwrap().worktree.as_ref().unwrap().mode == WorktreeMode::NewBranch, "topic exists now");
        app.dialog.as_mut().unwrap().value = "mine".into();
        app.set_worktree_parent(trees.to_string_lossy().into());
        app.confirm_dialog();
    });
    settle(win, cx);
    let mine = trees.join("mine").to_string_lossy().into_owned();
    assert_eq!(git::head_sha(&mine), git::head_sha(&path));
    assert_eq!(git::branch_upstream(&mine, "mine"), None);
}

#[test]
fn a_commit_or_tag_can_be_checked_out_without_a_branch() {
    let place = place();
    place.git(&["tag", "v1"]);
    let head = place.git(&["rev-parse", "HEAD"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&place.root]);
    show(win, cx, "refs/tags/v1");
    assert!(bounds(win, cx, "worktree-detached-note").is_none());
    let top = bounds(win, cx, "worktree-detached").unwrap().origin.y;
    click(win, cx, "worktree-detached");
    assert!(bounds(win, cx, "worktree-detached-note").is_some(), "it says what happens to new commits");
    let moved = bounds(win, cx, "worktree-detached").unwrap().origin.y - top;
    assert!(moved.abs() < px(4.), "the tabs moved by {moved:?}");
    assert_eq!(folder(win, cx), place.path("app-worktrees/v1"));
    type_text(win, cx, &head[..8]);
    click(win, cx, &format!("worktree-ref:{}", &head[..8]));
    let path = folder(win, cx);
    assert_eq!(path, place.path(&format!("app-worktrees/{}", &head[..7])));
    with(win, cx, App::confirm_dialog);
    settle(win, cx);
    assert_eq!((branch_of(&path), git::head_sha(&path)), (String::new(), Some(head)));
    show(win, cx, "");
    with(win, cx, |app| {
        app.choose_worktree_start("abcdef12");
        assert!(app.error && app.notice.contains("no commit"));
    });
}

#[test]
fn mistakes_are_explained_before_git_runs() {
    let place = place();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&place.root]);
    show(win, cx, "");
    let name = |cx: &mut TestAppContext, name: &str| {
        with(win, cx, |app| app.dialog.as_mut().unwrap().value = name.into());
        problem(win, cx)
    };
    assert!(name(cx, "side").unwrap().contains("already exists"));
    assert!(name(cx, "bad..name").unwrap().contains("does not allow"));
    assert_eq!(name(cx, "good"), None);
    std::fs::create_dir(place.path("full")).unwrap();
    std::fs::write(place.path("full/x"), "").unwrap();
    for (path, reason) in [
        ("trees/x".to_owned(), "full path"),
        (place.path("full"), "not empty"),
        (place.path("full/x/y"), "is a file"),
        (place.root.clone(), "already registered"),
    ] {
        set_folder(win, cx, &path);
        assert!(problem(win, cx).unwrap().contains(reason), "{path}");
    }
    with(win, cx, App::confirm_dialog);
    with(win, cx, |app| assert!(app.error && app.task.is_none() && app.dialog.is_some()));
    set_folder(win, cx, &place.path("app/inside"));
    assert_eq!(problem(win, cx), None);
    with(win, cx, |app| assert!(app.dialog.as_ref().unwrap().worktree.as_ref().unwrap().note.is_some()));
    // A leading ~ is the home folder, never a folder called "~".
    set_folder(win, cx, "~/gitscylla-test-only/x");
    assert_eq!(problem(win, cx), None);
    assert!(Path::new(&platform::expand_tilde("~/gitscylla-test-only")).is_absolute());
}

#[test]
fn a_failure_brings_the_form_back_as_it_was() {
    let place = place();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&place.root]);
    show(win, cx, "");
    with(win, cx, |app| {
        app.dialog.as_mut().unwrap().value = "late".into();
        app.sync_worktree_form();
    });
    place.git(&["branch", "late"]); // Made elsewhere after the form was checked.
    with(win, cx, App::confirm_dialog);
    settle(win, cx);
    with(win, cx, |app| {
        let dialog = app.dialog.as_ref().expect("the form is back");
        assert_eq!(dialog.value, "late");
        assert!(dialog.worktree.as_ref().unwrap().failure.as_ref().unwrap().contains("already exists"));
        assert!(app.pending_worktree.is_none());
    });
}

#[test]
fn removing_lists_ignored_files_and_needs_a_tick_for_unsaved_work() {
    let place = place();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&place.root]);
    let tree = place.add(win, cx, "work");
    std::fs::write(place.path("app/.git/info/exclude"), ".env\n").unwrap();
    std::fs::write(place.path("trees/work/.env"), "secret").unwrap();
    let removal = git::worktree_removal(&place.root, &tree).unwrap();
    assert!(removal.text.contains("Ignored files that will be deleted  ·  1\n  .env") && !removal.needs_force);

    std::fs::write(place.path("trees/work/draft.txt"), "draft").unwrap();
    menu(win, cx, "Worktree actions", &tree);
    click(win, cx, "menu:Remove worktree");
    with(win, cx, |app| {
        let preview = app.dialog.as_ref().unwrap().preview.clone().unwrap().unwrap();
        assert!(preview.contains("draft.txt  (untracked)") && preview.contains(".env") && preview.contains("Branch work"));
        app.confirm_dialog();
        assert!(app.error && app.task.is_none());
    });
    assert!(Path::new(&tree).exists());
    click(win, cx, "worktree-force");
    with(win, cx, App::confirm_dialog);
    settle(win, cx);
    with(win, cx, |app| assert!(!app.error, "{}", app.notice));
    assert!(!Path::new(&tree).exists());
    assert_eq!(place.git(&["branch", "--list", "work"]), "work");
}

#[test]
fn the_open_worktree_can_be_removed() {
    let place = place();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&place.root]);
    let tree = place.add(win, cx, "work");
    with(win, cx, |app| app.open_worktree(&tree));
    settle(win, cx);
    with(win, cx, |app| {
        assert_eq!(app.repo.root, tree);
        app.dialog("Remove worktree", &tree);
        app.confirm_dialog();
    });
    settle(win, cx);
    with(win, cx, |app| {
        assert!(!app.error, "{}", app.notice);
        assert_eq!(app.repo.root, place.root);
        assert_eq!(app.session.open_tabs, std::slice::from_ref(&place.root));
        assert!(!app.session.paths.contains(&tree));
    });
}

#[test]
fn missing_and_locked_worktrees_can_be_sorted_out() {
    let place = place();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&place.root]);
    let (gone, kept) = (place.add(win, cx, "gone"), place.add(win, cx, "kept"));
    menu(win, cx, "Worktrees section actions", "WORKTREES");
    assert!(!has_item(win, cx, "Clean up missing worktrees"));
    std::fs::remove_dir_all(&gone).unwrap();
    reload(win, cx);

    // Checking out the branch leads to clearing the record, and then works.
    with(win, cx, |app| {
        app.action("Checkout branch", &["switch", "--", "gone"]);
        assert_eq!(app.dialog.as_ref().unwrap().kind, "Remove worktree");
        assert!(app.dialog.as_ref().unwrap().preview.as_ref().unwrap().as_ref().unwrap().contains("already gone"));
        app.confirm_dialog();
    });
    settle(win, cx);
    with(win, cx, |app| app.action("Checkout branch", &["switch", "--", "gone"]));
    settle(win, cx);
    with(win, cx, |app| assert_eq!((app.repo.branch.as_str(), app.error), ("gone", false), "{}", app.notice));

    menu(win, cx, "Worktree actions", &kept);
    click(win, cx, "menu:Lock worktree");
    with(win, cx, |app| app.dialog("Remove worktree", &kept));
    with(win, cx, |app| {
        assert!(app.dialog.as_ref().unwrap().preview.as_ref().unwrap().as_ref().unwrap_err().contains("locked"));
    });
    menu(win, cx, "Worktree actions", &kept);
    click(win, cx, "menu:Unlock worktree");
    with(win, cx, |app| assert!(app.repo.worktrees.iter().all(|tree| tree.locked.is_none())));

    std::fs::remove_dir_all(&kept).unwrap();
    reload(win, cx);
    menu(win, cx, "Worktrees section actions", "WORKTREES");
    click(win, cx, "menu:Clean up missing worktrees");
    with(win, cx, App::confirm_dialog);
    settle(win, cx);
    with(win, cx, |app| assert_eq!((app.repo.worktrees.len(), app.error), (1, false), "{}", app.notice));
}

#[test]
fn menus_only_offer_what_a_worktree_allows() {
    let place = place();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&place.root]);
    let tree = place.add(win, cx, "work");
    menu(win, cx, "Worktree actions", &place.root);
    for item in ["Open worktree", "Remove worktree", "Lock worktree"] {
        assert!(!has_item(win, cx, item), "{item} on the main worktree");
    }
    assert!(has_item(win, cx, "Copy worktree path"));
    menu(win, cx, "Worktree actions", &tree);
    assert!(has_item(win, cx, "Open worktree") && has_item(win, cx, "Remove worktree"));
    // The branch is in use, so its menu opens that worktree, and checking it out offers the same.
    menu(win, cx, "Branch actions", "work");
    assert!(!has_item(win, cx, "Create worktree from branch"));
    with(win, cx, |app| {
        app.ref_menu = None;
        app.action("Checkout", &["switch", "--", "work"]);
        assert_eq!(app.dialog.as_ref().unwrap().kind, "Open worktree");
        app.confirm_dialog();
    });
    settle(win, cx);
    with(win, cx, |app| assert_eq!(app.repo.root, tree));
    assert!(git::worktree_removal(&place.root, &place.root).unwrap_err().contains("main worktree"));
}

#[test]
fn worktrees_are_read_and_named_clearly() {
    let out = b"worktree /r/app.git\0bare\0\0worktree /r/x/feature-a\0HEAD 1234567890\0branch refs/heads/feature/a\0locked usb\0\0\
        worktree /r/x/old\0HEAD 1234567890\0detached\0prunable gone\0\0";
    let trees = git::parse_worktrees(out);
    assert!(trees[0].main && trees[0].bare && !trees[1].main);
    assert_eq!((trees[1].branch.as_deref(), trees[1].locked.as_deref()), (Some("feature/a"), Some("usb")));
    let mut tree = trees[1].clone();
    tree.missing = false;
    assert_eq!(crate::workspace::worktree_row_text(&tree), "feature/a  ·  locked");
    assert_eq!(crate::workspace::worktree_row_text(&trees[2]), "no branch, at 1234567  ·  missing  ·  old");
    assert_eq!(worktree_folder_name("feature/a b:c"), "feature-a-b-c");
    assert_eq!(worktree_folder_name("/..."), "");
}

#[test]
fn an_empty_repository_says_what_to_do_first() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().to_string_lossy().into_owned();
    git::run(&root, &["init"]).unwrap();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&root]);
    show(win, cx, "");
    assert!(problem(win, cx).unwrap().contains("first commit"));
}
