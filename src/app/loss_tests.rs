//! Cases where Git deletes or replaces files that it doesn't keep anywhere. The app must refuse them.

use super::action_tests::{act, add_origin, assert_ok, assert_refused, confirm, started, Ui};
use super::state_tests::{refresh, Fixture};
use crate::*;
use git::ops_tests::{commit_file, init_repo};
use gpui::TestAppContext;

fn mkdir(repo: &Fixture, path: &str) {
    std::fs::create_dir_all(repo.dir.path().join(path)).unwrap();
}

/// `a.txt` was a tracked file, and is now a folder with a new and an ignored file.
fn file_became_a_folder() -> Fixture {
    let (repo, _) = started();
    commit_file(&repo.root, ".gitignore", "*.key\n", "ignore");
    commit_file(&repo.root, "b.txt", "one\n", "b");
    std::fs::remove_file(repo.dir.path().join("a.txt")).unwrap();
    mkdir(&repo, "a.txt");
    repo.write("a.txt/my.key", "secret\n");
    repo.write("b.txt", "edited\n");
    repo
}

fn stashes(repo: &Fixture) -> usize {
    repo.git(&["stash", "list"]).lines().count()
}

#[test]
fn stashing_never_deletes_what_took_the_place_of_a_file() {
    let repo = file_became_a_folder();
    repo.write("a.txt/new", "new\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| app.action("Stash", &["stash", "push"]));
    assert_refused(&app, cx, "untracked path a.txt/");
    confirm(&app, cx, "Save stash", "", |_| {});
    assert_refused(&app, cx, "ignored path a.txt/my.key");
    act(&app, cx, |app| {
        app.changes = app::network::Changes::SetAside;
        app.start("Checkout branch", app.repo.root.clone(), ["switch", "--detach", "HEAD~1"].map(String::from).to_vec(), true);
    });
    assert_refused(&app, cx, "untracked path a.txt/");
    assert_eq!((repo.read("a.txt/my.key"), repo.read("a.txt/new"), repo.read("b.txt")), ("secret\n".into(), "new\n".into(), "edited\n".into()));
    assert_eq!(stashes(&repo), 0);

    // Without the ignored file, a stash with new files keeps everything.
    std::fs::remove_file(repo.dir.path().join("a.txt/my.key")).unwrap();
    confirm(&app, cx, "Save stash", "", |_| {});
    assert_ok(&app, cx);
    assert_eq!((repo.read("a.txt"), repo.git(&["show", "stash@{0}^3:a.txt/new"])), ("one\n".into(), "new".into()));
}

#[test]
fn a_file_that_is_no_longer_tracked_can_still_be_stashed() {
    let (repo, _) = started();
    commit_file(&repo.root, ".gitignore", "a.txt\n", "ignore");
    repo.git(&["rm", "--cached", "a.txt"]);
    repo.write("a.txt", "mine\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| app.action("Stash", &["stash", "push"]));
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["show", "stash@{0}:a.txt"]), "mine");
}

#[test]
fn taking_changes_out_of_a_stash_never_replaces_an_ignored_file() {
    let (repo, _) = started();
    commit_file(&repo.root, "b.txt", "one\n", "b");
    repo.write(".env", "old\n");
    repo.write("a.txt", "two\n");
    repo.git(&["add", ".env", "a.txt"]);
    repo.git(&["stash"]);
    commit_file(&repo.root, ".gitignore", ".env\n", "ignore");
    repo.write(".env", "secret\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| app.action("Apply stash", &["stash", "apply", "stash@{0}"]));
    assert_refused(&app, cx, "ignored path .env");
    confirm(&app, cx, "Pop stash", "stash@{0}", |_| {});
    assert_refused(&app, cx, "ignored path .env");
    confirm(&app, cx, "Create branch from stash", "topic", |dialog| dialog.extra = "stash@{0}".into());
    assert_refused(&app, cx, "ignored path .env");
    assert_eq!((repo.read(".env"), repo.read("a.txt"), stashes(&repo)), ("secret\n".into(), "one\n".into(), 1));

    std::fs::remove_file(repo.dir.path().join(".env")).unwrap();
    // The commit under the stash has this file, which only a new branch would bring back.
    repo.git(&["rm", "--cached", "b.txt"]);
    commit_file(&repo.root, ".gitignore", ".env\nb.txt\n", "ignore more");
    repo.write("b.txt", "private\n");
    refresh(&app, cx);
    confirm(&app, cx, "Create branch from stash", "topic", |dialog| dialog.extra = "stash@{0}".into());
    assert_refused(&app, cx, "ignored path b.txt");
    confirm(&app, cx, "Pop stash", "stash@{0}", |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.read("b.txt"), "private\n");
    assert_eq!((repo.read(".env"), repo.read("a.txt"), stashes(&repo)), ("old\n".into(), "two\n".into(), 0));
}

#[test]
fn discarding_a_deletion_never_deletes_the_folder_in_its_place() {
    let repo = file_became_a_folder();
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Discard file changes", "a.txt", |_| {});
    assert_refused(&app, cx, "a.txt is now a folder");
    assert_eq!(repo.read("a.txt/my.key"), "secret\n");
}

#[test]
fn a_repository_in_the_place_of_a_file_is_never_deleted() {
    let (repo, first) = started();
    commit_file(&repo.root, "b.txt", "one\n", "b");
    repo.git(&["branch", "topic"]);
    let inner = repo.dir.path().join("a.txt");
    std::fs::remove_file(&inner).unwrap();
    git::run(&repo.root, &["init", "a.txt"]).unwrap();
    let inner = inner.to_str().unwrap();
    for (key, value) in [("user.name", "T"), ("user.email", "t@example.invalid")] {
        git::run(inner, &["config", key, value]).unwrap();
    }
    let work = commit_file(inner, "work", "work\n", "work");
    repo.write("a.txt/unsaved", "unsaved\n");
    repo.write("b.txt", "edited\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let refused = |cx: &mut TestAppContext| {
        assert_refused(&app, cx, "would delete the repository in a.txt");
        assert_eq!(git::head_sha(inner), Some(work.clone()));
        assert_eq!(repo.read("a.txt/unsaved"), "unsaved\n");
    };
    for args in [&["stash", "push"][..], &["stash", "push", "-u"]] {
        act(&app, cx, |app| app.action("Stash", args));
        refused(cx);
    }
    confirm(&app, cx, "Discard all changes", "", |_| {});
    refused(cx);
    confirm(&app, cx, "Reset Hard", &first, |_| {});
    refused(cx);

    // Even when it is a submodule and the other commit has the file.
    repo.write("b.txt", "one\n");
    repo.git(&["add", "a.txt"]);
    repo.git(&["commit", "-m", "submodule"]);
    refresh(&app, cx);
    confirm(&app, cx, "Checkout branch", "topic", |_| {});
    refused(cx);
    confirm(&app, cx, "Checkout commit", &first, |_| {});
    refused(cx);
    commit_file(&repo.root, "b.txt", "two\n", "later");
    repo.git(&["update-ref", "refs/heads/topic", &repo.git(&["commit-tree", "topic^{tree}", "-p", "topic", "-m", "theirs"])]);
    refresh(&app, cx);
    confirm(&app, cx, "Rebase onto branch", "topic", |_| {});
    refused(cx);
}

#[test]
fn moving_to_another_version_never_drops_staged_files() {
    // The other version has a file `d` and a folder `k`.
    for (staged, pulls) in [("d/new", false), ("k", false), ("d/new", true), ("k", true)] {
        let (repo, _) = started();
        let bare = add_origin(&repo);
        repo.git(&["switch", "-c", "topic"]);
        commit_file(&repo.root, "d", "file\n", "file");
        commit_file(&repo.root, "k/in", "folder\n", "folder");
        repo.git(&["push", "origin", "topic:main"]);
        repo.git(&["switch", "main"]);
        mkdir(&repo, "d");
        repo.write(staged, "new\n");
        repo.git(&["add", staged]);
        let cx = &mut TestAppContext::single();
        let app = repo.open(cx);
        if pulls {
            pull(&app, cx, PullMode::PullMerge);
        } else {
            confirm(&app, cx, "Checkout branch", "topic", |_| {});
        }
        assert_refused(&app, cx, &format!("They put {staged} where"));
        assert_eq!((repo.read(staged), repo.git(&["branch", "--show-current"])), ("new\n".into(), "main".into()));
        // The offer keeps them in a stash.
        app.update(cx, |app, _| assert!(app.dialog.as_ref().is_some_and(|dialog| dialog.request.is_some())));
        act(&app, cx, |app| app.confirm_dialog());
        assert_eq!(repo.git(&["show", "HEAD:k/in"]), "folder", "it moved");
        assert_eq!(repo.git(&["show", &format!("stash@{{0}}:{staged}")]), "new");
        drop(bare);
    }
}

#[test]
fn a_staged_folder_in_the_place_of_a_file_survives_a_checkout() {
    let (repo, _) = started();
    repo.git(&["switch", "-c", "topic"]);
    mkdir(&repo, "d");
    commit_file(&repo.root, "d/in", "theirs\n", "folder");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "d", "file\n", "file");
    repo.git(&["rm", "d"]);
    mkdir(&repo, "d");
    repo.write("d/in", "mine\n");
    repo.git(&["add", "d/in"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Checkout branch", "topic", |_| {});
    assert_refused(&app, cx, "They put d/in where");
    assert_eq!(repo.read("d/in"), "mine\n");
    // Nothing changes places when a new branch starts here.
    app.update(cx, |app, _| app.dialog = None);
    confirm(&app, cx, "Create branch", "new", |_| {});
    assert_ok(&app, cx);
    let head = repo.git(&["rev-parse", "HEAD"]);
    confirm(&app, cx, "Create branch at commit", "newer", |dialog| dialog.extra = head);
    assert_ok(&app, cx);
    assert_eq!((repo.read("d/in"), repo.git(&["branch", "--show-current"])), ("mine\n".into(), "newer".into()));
}

#[test]
fn aborting_a_rebase_never_deletes_an_ignored_file() {
    let (repo, _) = started();
    commit_file(&repo.root, ".gitignore", "*.key\n", "ignore");
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "a.txt", "topic\n", "topic");
    commit_file(&repo.root, "d", "file\n", "file");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "a.txt", "main\n", "main");
    repo.git(&["switch", "topic"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Rebase onto branch", "main", |_| {});
    app.read_with(cx, |app, _| assert!(app.repo.has_conflicts(), "{}", app.notice));
    mkdir(&repo, "d");
    repo.write("d/my.key", "secret\n");
    confirm(&app, cx, "Abort operation", "", |_| {});
    assert_refused(&app, cx, "Aborting would overwrite the ignored path d/my.key");
    assert_eq!(repo.read("d/my.key"), "secret\n");
    std::fs::remove_dir_all(repo.dir.path().join("d")).unwrap();
    confirm(&app, cx, "Abort operation", "", |_| {});
    assert_ok(&app, cx);
    assert_eq!((repo.read("d"), repo.read("a.txt")), ("file\n".into(), "topic\n".into()));
}

#[test]
fn a_pull_that_fails_never_deletes_what_took_the_place_of_a_folder() {
    let (repo, _) = started();
    commit_file(&repo.root, "d/in", "in\n", "folder");
    let bare = add_origin(&repo);
    commit_file(&repo.root, "mine.txt", "mine\n", "mine");
    let other = colleague(&bare);
    let path = other.path().to_str().unwrap();
    commit_file(path, "theirs.txt", "theirs\n", "theirs");
    git::run(path, &["push", "origin", "HEAD:main"]).unwrap();
    std::fs::remove_dir_all(repo.dir.path().join("d")).unwrap();
    repo.write("d", "new\n");
    repo.write("theirs.txt", "draft\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    pull(&app, cx, PullMode::PullMerge);
    assert_refused(&app, cx, "Pull would overwrite the untracked path d.");
    assert_eq!((repo.read("d"), repo.read("theirs.txt")), ("new\n".into(), "draft\n".into()));
    // Without anything to pull, it doesn't matter.
    repo.git(&["push", "--force", "origin", "main"]);
    commit_file(&repo.root, "mine.txt", "more\n", "not pushed");
    pull(&app, cx, PullMode::PullMerge);
    assert_ok(&app, cx);
}

#[test]
fn a_rebase_onto_a_shortened_branch_never_replaces_an_ignored_file() {
    let (repo, _) = started();
    commit_file(&repo.root, ".env", "old\n", "env");
    repo.git(&["rm", ".env"]);
    commit_file(&repo.root, ".gitignore", ".env\n", "ignore");
    let bare = add_origin(&repo);
    commit_file(&repo.root, "mine.txt", "mine\n", "mine");
    repo.write(".env", "secret\n");
    let other = colleague(&bare);
    git::run(other.path().to_str().unwrap(), &["push", "--force", "origin", "origin/main^:main"]).unwrap();
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    pull(&app, cx, PullMode::PullRebase);
    assert_refused(&app, cx, "ignored path .env");
    assert_eq!(repo.read(".env"), "secret\n");
}

const MODES: [PullMode; 3] = [PullMode::PullMerge, PullMode::PullFfOnly, PullMode::PullRebase];

fn pull(app: &Ui, cx: &mut TestAppContext, mode: PullMode) {
    act(app, cx, |app| app.execute_specific_pull_mode(mode));
}

/// A second clone of the server, as another person would have.
fn colleague(bare: &tempfile::TempDir) -> tempfile::TempDir {
    let clone = tempfile::tempdir().unwrap();
    init_repo(&clone);
    let path = clone.path().to_str().unwrap();
    git::run(path, &["remote", "add", "origin", bare.path().to_str().unwrap()]).unwrap();
    git::run(path, &["fetch", "origin"]).unwrap();
    git::run(path, &["reset", "--hard", "origin/main"]).unwrap();
    git::run(path, &["branch", "-u", "origin/main"]).unwrap();
    clone
}

#[test]
fn a_pull_never_replaces_an_ignored_file() {
    for mode in MODES {
        let (repo, _) = started();
        commit_file(&repo.root, ".gitignore", ".env\n", "ignore");
        let bare = add_origin(&repo);
        let other = colleague(&bare);
        let path = other.path().to_str().unwrap();
        std::fs::write(other.path().join(".env"), "theirs\n").unwrap();
        git::run(path, &["add", "-f", ".env"]).unwrap();
        git::run(path, &["commit", "-m", "env"]).unwrap();
        git::run(path, &["push", "origin", "HEAD:main"]).unwrap();
        repo.write(".env", "mine\n");
        let head = repo.git(&["rev-parse", "HEAD"]);
        let cx = &mut TestAppContext::single();
        let app = repo.open(cx);
        pull(&app, cx, mode);
        assert_refused(&app, cx, "ignored path .env");
        assert_eq!((repo.read(".env"), repo.git(&["rev-parse", "HEAD"])), ("mine\n".into(), head));

        std::fs::remove_file(repo.dir.path().join(".env")).unwrap();
        pull(&app, cx, mode);
        assert_ok(&app, cx);
        assert_eq!(repo.read(".env"), "theirs\n");

        // An ignored file that they only removed since doesn't stand in the way.
        repo.git(&["rm", ".env"]);
        repo.git(&["commit", "-m", "remove"]);
        repo.write(".env", "mine again\n");
        refresh(&app, cx);
        pull(&app, cx, mode);
        assert_ok(&app, cx);
        assert_eq!(repo.read(".env"), "mine again\n");
    }
}

#[test]
fn a_pull_does_exactly_what_git_does() {
    // (their commits rewritten, our own commit, setting, the change we haven't committed)
    let cases = [
        (false, false, None, None),
        (false, true, None, None),
        (true, true, None, None),
        (false, false, Some("false"), None),
        (false, true, Some("only"), None),
        (false, true, None, Some("mine.txt")),
        (false, false, None, Some("a.txt")),
        (false, false, None, Some("theirs.txt")),
    ];
    for (rewritten, own, ff, dirty) in cases {
        for (mode, flags) in MODES.into_iter().zip([&["--no-rebase"][..], &["--ff-only", "--no-rebase"], &["--rebase"]]) {
            let what = format!("{mode:?} {rewritten} {own} {ff:?} {dirty:?}");
            let (repo, _) = started();
            commit_file(&repo.root, "old.txt", "old\n", "to be rewritten");
            let bare = add_origin(&repo);
            if own {
                commit_file(&repo.root, "mine.txt", "mine\n", "mine");
            }
            if let Some(ff) = ff {
                repo.git(&["config", "pull.ff", ff]);
            }
            let other = colleague(&bare);
            let path = other.path().to_str().unwrap();
            if rewritten {
                git::run(path, &["reset", "--hard", "HEAD^"]).unwrap();
            }
            commit_file(path, "theirs.txt", "theirs\n", "theirs");
            git::run(path, &["push", "--force", "origin", "HEAD:main"]).unwrap();
            if let Some(file) = dirty {
                repo.write(file, "draft\n");
            }

            let twin = tempfile::tempdir().unwrap();
            let twin_root = twin.path().join("twin");
            assert!(std::process::Command::new("cp").args(["-Rp", &repo.root]).arg(&twin_root).status().unwrap().success());
            let twin_root = twin_root.to_str().unwrap();
            let plain = git::run(twin_root, &[&["pull", "--no-autostash", "--no-edit"], flags].concat());

            let cx = &mut TestAppContext::single();
            let app = repo.open(cx);
            pull(&app, cx, mode);
            if mode == PullMode::PullRebase && dirty == Some("a.txt") {
                // Git refuses because of any edit, but moving forward leaves this one alone.
                assert_ok(&app, cx);
                assert_eq!((repo.read("a.txt"), repo.read("theirs.txt")), ("draft\n".into(), "theirs\n".into()));
                continue;
            }
            app.read_with(cx, |app, _| assert_eq!(app.error, plain.is_err(), "{what}: {} / {plain:?}", app.notice));
            for look in [&["log", "--format=%an %s %p%n%b", "--no-abbrev", "--topo-order", "--format=%an %s %T"][..], &["status", "--porcelain"], &["rev-parse", "HEAD^{tree}"]] {
                assert_eq!(repo.git(look), git::run(twin_root, look).unwrap().trim(), "{what}: {look:?}");
            }
        }
    }
}
