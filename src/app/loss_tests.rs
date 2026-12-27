//! Cases where Git deletes or replaces files that it doesn't keep anywhere. The app must refuse them.

use super::action_tests::{act, add_origin, assert_ok, assert_refused, confirm, push_from_elsewhere, started, Ui};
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
fn stashing_staged_changes_never_stops_halfway() {
    let (repo, _) = started();
    let text = |first: &str, last: &str| format!("{first}\n2\n3\n4\n5\n6\n7\n8\n{last}\n");
    commit_file(&repo.root, "z", "z\n", "z");
    commit_file(&repo.root, "a.txt", &text("1", "9"), "long");
    repo.write("a.txt", &text("staged", "9"));
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", &text("mine", "9"));
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let stash = |cx: &mut TestAppContext| {
        refresh(&app, cx);
        confirm(&app, cx, "Save stash", "", |dialog| dialog.stash_staged_only = true);
    };
    stash(cx);
    assert_refused(&app, cx, "can't be separated from other edits in the same place (patch failed: a.txt:1)");
    assert_eq!((repo.read("a.txt"), stashes(&repo)), (text("mine", "9"), 0));

    // `z` can't come back while a new file is in the folder in its place.
    repo.write("a.txt", &text("staged", "mine"));
    repo.git(&["rm", "z"]);
    mkdir(&repo, "z");
    repo.write("z/new", "new\n");
    stash(cx);
    assert_refused(&app, cx, "untracked path z/");
    assert_eq!((repo.read("a.txt"), repo.read("z/new"), stashes(&repo)), (text("staged", "mine"), "new\n".into(), 0));

    // Edits elsewhere in the file stay, and so does a new file with nothing staged.
    std::fs::remove_dir_all(repo.dir.path().join("z")).unwrap();
    repo.write("new", "new\n");
    repo.git(&["add", "-N", "new"]);
    stash(cx);
    assert_ok(&app, cx);
    assert_eq!((repo.read("a.txt"), repo.read("z"), stashes(&repo)), (text("1", "mine"), "z\n".into(), 1));
    assert_eq!(repo.read("new"), "new\n");
}

#[test]
fn a_sparse_checkout_never_replaces_an_untracked_file() {
    let (repo, _) = started();
    let bare = add_origin(&repo);
    let _ = &bare;
    repo.git(&["switch", "-c", "topic"]);
    let topic = commit_file(&repo.root, "new", "theirs\n", "topic");
    repo.git(&["switch", "main"]);
    repo.git(&["push", "origin", "topic:main"]);
    repo.git(&["sparse-checkout", "set", "--no-cone", "/*", "!/d/"]);
    repo.write("new", "mine\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    for (kind, value) in [
        ("Checkout branch", "topic"), ("Checkout commit", &topic), ("Merge branch", "topic"),
        ("Rebase onto branch", "topic"), ("Cherry-pick commit", &topic),
    ] {
        confirm(&app, cx, kind, value, |_| {});
        assert_refused(&app, cx, "would overwrite the untracked path new");
        assert_eq!((repo.read("new"), repo.git(&["branch", "--show-current"])), ("mine\n".into(), "main".into()), "{kind}");
        app.update(cx, |app, _| app.dialog = None);
    }
    for mode in [PullMode::PullFfOnly, PullMode::PullMerge, PullMode::PullRebase] {
        act(&app, cx, |app| app.execute_specific_pull_mode(mode));
        assert_refused(&app, cx, "would overwrite the untracked path new");
        assert_eq!(repo.read("new"), "mine\n");
        app.update(cx, |app, _| app.dialog = None);
    }
    // Nothing is in the way any more.
    std::fs::remove_file(repo.dir.path().join("new")).unwrap();
    repo.write("other", "mine\n");
    confirm(&app, cx, "Checkout branch", "topic", |_| {});
    assert_ok(&app, cx);
    assert_eq!((repo.read("new"), repo.read("other")), ("theirs\n".into(), "mine\n".into()));
}

#[test]
fn unstaged_edits_outside_a_sparse_checkout_come_back() {
    for set_aside in [false, true] {
        let (repo, _) = started();
        let away = commit_file(&repo.root, "other", "other\n", "other");
        repo.git(&["branch", "topic"]);
        repo.git(&["reset", "--hard", "HEAD~1"]);
        mkdir(&repo, "d");
        commit_file(&repo.root, "d/[c]", "base\n", "d");
        repo.git(&["sparse-checkout", "set", "--no-cone", "/*", "!/d/"]);
        mkdir(&repo, "d");
        repo.write("d/[c]", "staged\n");
        repo.git(&["--literal-pathspecs", "add", "--sparse", "--", "d/[c]"]);
        repo.write("d/[c]", "mine\n");
        let cx = &mut TestAppContext::single();
        if set_aside {
            let app = repo.open(cx);
            confirm(&app, cx, "Merge branch", "topic", |_| {});
            app.read_with(cx, |app, _| assert!(app.dialog.as_ref().is_some_and(|dialog| dialog.request.is_some()), "{}", app.notice));
            act(&app, cx, |app| app.confirm_dialog());
            assert_ok(&app, cx);
            repo.git(&["merge-base", "--is-ancestor", &away, "HEAD"]);
        } else {
            repo.git(&["stash", "push"]);
            let app = repo.open(cx);
            confirm(&app, cx, "Pop stash", "stash@{0}", |dialog| dialog.restore_stash_index = true);
            assert_ok(&app, cx);
        }
        assert_eq!((repo.read("d/[c]"), repo.git(&["show", ":d/[c]"]), stashes(&repo)), ("mine\n".into(), "staged".into(), 0));
    }
}

#[test]
fn a_stash_stays_when_a_file_outside_a_sparse_checkout_has_changed() {
    let (repo, _) = started();
    mkdir(&repo, "d");
    let text = |first: &str, last: &str| format!("{first}\n2\n3\n4\n5\n6\n7\n8\n{last}\n");
    commit_file(&repo.root, "d/c", &text("1", "9"), "d");
    repo.write("d/c", &text("staged", "9"));
    repo.git(&["add", "d/c"]);
    repo.write("d/c", &text("mine", "9"));
    repo.git(&["stash", "push"]);
    commit_file(&repo.root, "d/c", &text("1", "newer"), "newer");
    repo.git(&["sparse-checkout", "set", "--no-cone", "/*", "!/d/"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Pop stash", "stash@{0}", |dialog| dialog.restore_stash_index = true);
    assert_refused(&app, cx, "d/c is outside the sparse checkout, and has changed since. stash@{0} keeps a full copy.");
    assert_eq!((repo.git(&["show", "stash@{0}:d/c"]), stashes(&repo)), (text("mine", "9").trim().into(), 1));
}

#[test]
fn a_pull_that_fails_keeps_edits_outside_a_sparse_checkout() {
    // The setting makes Git merge even where it could move forward.
    for no_ff in [false, true] {
        let (repo, _) = started();
        mkdir(&repo, "d");
        commit_file(&repo.root, "d/c", "base\n", "d");
        commit_file(&repo.root, "z", "z\n", "z");
        let bare = add_origin(&repo);
        push_from_elsewhere(&bare, "a.txt");
        if no_ff {
            repo.git(&["config", "pull.ff", "false"]);
        } else {
            commit_file(&repo.root, "own", "own\n", "own");
        }
        repo.git(&["sparse-checkout", "set", "--no-cone", "/*", "!/d/"]);
        repo.write("z", "staged\n");
        repo.git(&["add", "z"]);
        repo.write("a.txt", "mine\n");
        mkdir(&repo, "d");
        repo.write("d/c", "mine\n");
        let cx = &mut TestAppContext::single();
        let app = repo.open(cx);
        pull(&app, cx, PullMode::PullMerge);
        // It offers to set the changes aside, which can restore them.
        app.read_with(cx, |app, _| assert!(app.dialog.as_ref().is_some_and(|dialog| dialog.request.is_some()), "{}", app.notice));
        assert_eq!((repo.read("d/c"), repo.read("a.txt"), repo.read("z")), ("mine\n".into(), "mine\n".into(), "staged\n".into()));
    }
}

/// The same as Git LFS stores, so that the test doesn't need it.
fn lfs_pointer(id: char, size: usize) -> String {
    format!("version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {size}\n", id.to_string().repeat(64))
}

#[test]
fn lfs_files_are_only_used_as_a_whole() {
    let (repo, _) = started();
    let root = &repo.root;
    commit_file(root, "f.dat", &lfs_pointer('a', 14), "base");
    repo.write("f.dat", &lfs_pointer('b', 22));
    let diff = git::run(root, &["diff", "--", "f.dat"]).unwrap();
    let line = diff.lines().position(|line| line.starts_with("+oid")).unwrap();
    for use_lines in [git::stage_lines, git::unstage_lines, git::discard_lines] {
        assert!(use_lines(root, &diff, &[line]).unwrap_err().contains("stored with Git LFS"));
    }
    git::apply_hunk(root, &diff, 0, false).unwrap();
    assert_eq!(repo.git(&["show", ":f.dat"]), lfs_pointer('b', 22).trim());

    repo.git(&["commit", "-m", "ours"]);
    repo.git(&["switch", "-c", "topic", "HEAD~1"]);
    commit_file(root, "f.dat", &lfs_pointer('c', 7), "theirs");
    let _ = git::run(root, &["merge", "main"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| app.resolve_file("f.dat".into()));
    assert_refused(&app, cx, "Use Checkout Ours/Theirs to resolve a file stored with Git LFS.");
    app.read_with(cx, |app, _| assert!(app.merge.is_none() && !app.notice.contains("external")));
    assert!(git::guard_external_merge(root, "f.dat").unwrap_err().contains("Git LFS"));
    act(&app, cx, |app| app.resolve_conflict_side("f.dat", true));
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["show", ":f.dat"]), lfs_pointer('b', 22).trim());
}

#[test]
fn skipping_or_aborting_a_pick_never_deletes_an_ignored_file() {
    for (no_commit, action) in [(false, "Skip commit"), (true, "Abort conflicted changes")] {
        let (repo, _) = started();
        commit_file(&repo.root, ".gitignore", "*.key\n", "ignore");
        commit_file(&repo.root, "d", "file\n", "file");
        repo.git(&["switch", "-c", "topic"]);
        repo.git(&["rm", "d"]);
        let pick = commit_file(&repo.root, "a.txt", "topic\n", "topic");
        repo.git(&["switch", "main"]);
        commit_file(&repo.root, "a.txt", "main\n", "main");
        let cx = &mut TestAppContext::single();
        let app = repo.open(cx);
        confirm(&app, cx, "Cherry-pick commit", &pick, |dialog| dialog.no_commit = no_commit);
        app.read_with(cx, |app, _| assert!(app.repo.has_conflicts(), "{}", app.notice));
        // The commit deleted `d`, and now a folder takes its place.
        mkdir(&repo, "d");
        repo.write("d/my.key", "secret\n");
        confirm(&app, cx, action, "", |_| {});
        assert_refused(&app, cx, "ignored path d/my.key");
        assert_eq!(repo.read("d/my.key"), "secret\n", "{action}");
        std::fs::remove_dir_all(repo.dir.path().join("d")).unwrap();
        confirm(&app, cx, action, "", |_| {});
        assert_ok(&app, cx);
        assert_eq!((repo.read("d"), repo.read("a.txt")), ("file\n".into(), "main\n".into()));
    }
}

#[test]
fn taking_changes_out_of_a_stash_never_deletes_a_submodule() {
    for staged in [false, true] {
        let (repo, _source, _, _) = with_submodule();
        let sub = repo.dir.path().join("sub");
        let away = tempfile::tempdir().unwrap();
        let away = away.path().join("sub");
        repo.write("a.txt", "mine\n");
        if staged {
            // The folder is still there when the changes are stashed.
            repo.write("file", "file\n");
            let blob = repo.git(&["hash-object", "-w", "file"]);
            std::fs::remove_file(repo.dir.path().join("file")).unwrap();
            repo.git(&["update-index", "--force-remove", "sub"]);
            repo.git(&["update-index", "--add", "--cacheinfo", &format!("100644,{},sub", blob.trim())]);
            repo.git(&["stash", "push"]);
        } else {
            std::fs::rename(&sub, &away).unwrap();
            repo.write("sub", "file\n");
            repo.git(&["stash", "push"]);
            // Git puts an empty folder there.
            std::fs::remove_dir(&sub).unwrap();
            std::fs::rename(&away, &sub).unwrap();
        }
        repo.write("sub/unsaved", "unsaved\n");
        let cx = &mut TestAppContext::single();
        let app = repo.open(cx);
        for restore_index in [false, true] {
            confirm(&app, cx, "Pop stash", "stash@{0}", |dialog| dialog.restore_stash_index = restore_index);
            assert_refused(&app, cx, "would delete the repository in sub");
            assert_eq!((repo.read("sub/unsaved"), stashes(&repo)), ("unsaved\n".into(), 1));
        }
    }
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

/// `b.txt` is marked as unchanged and has a private edit. `topic` changes `a.txt` and `main` too.
fn hidden_edit() -> Fixture {
    let (repo, _) = started();
    commit_file(&repo.root, "b.txt", "shared\n", "b");
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "a.txt", "topic\n", "topic");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "a.txt", "main\n", "main");
    repo.git(&["update-index", "--assume-unchanged", "b.txt"]);
    repo.write("b.txt", "private\n");
    repo
}

#[test]
fn edits_in_a_file_marked_as_unchanged_are_kept() {
    let repo = hidden_edit();
    let first = repo.git(&["rev-parse", "HEAD~1"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let kept = |what: &str| {
        assert_eq!(repo.read("b.txt"), "private\n", "{what}");
        assert_eq!(repo.git(&["ls-files", "-v", "b.txt"]), "h b.txt", "{what}");
        let left: Vec<_> = std::fs::read_dir(repo.dir.path().join(".git")).unwrap().flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("gitscylla-hidden")).collect();
        assert!(left.is_empty(), "{what}");
    };
    repo.write("a.txt", "edited\n");
    confirm(&app, cx, "Save stash", "", |_| {});
    assert_ok(&app, cx);
    kept("stash");
    confirm(&app, cx, "Pop stash", "stash@{0}", |_| {});
    assert_ok(&app, cx);
    kept("pop");
    act(&app, cx, |app| {
        app.changes = app::network::Changes::SetAside;
        app.start("Checkout commit", app.repo.root.clone(), ["switch", "--detach", "HEAD~1"].map(String::from).to_vec(), true);
    });
    kept("set aside");
    repo.git(&["checkout", "-q", "-f", "main"]);
    repo.git(&["stash", "clear"]);
    repo.write("b.txt", "private\n");
    repo.write("a.txt", "edited\n");
    refresh(&app, cx);
    confirm(&app, cx, "Discard all changes", "", |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.read("a.txt"), "main\n");
    kept("discard all");
    confirm(&app, cx, "Rebase onto branch", "topic", |_| {});
    app.read_with(cx, |app, _| assert!(app.repo.has_conflicts(), "{}", app.notice));
    confirm(&app, cx, "Abort operation", "", |_| {});
    assert_ok(&app, cx);
    kept("abort");
    confirm(&app, cx, "Reset Hard", &first, |_| {});
    assert_ok(&app, cx);
    kept("reset");
    // Restoring a version is meant to replace the file, and so is undoing that.
    confirm(&app, cx, "Restore file version", "b.txt", |dialog| dialog.extra = "HEAD".into());
    assert_ok(&app, cx);
    assert_eq!(repo.read("b.txt"), "shared\n");
}

#[test]
fn removing_a_worktree_lists_hidden_edits() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let (repo, _) = started();
        let place = tempfile::tempdir().unwrap();
        let path = place.path().canonicalize().unwrap().join("tree");
        let path = path.to_str().unwrap();
        repo.git(&["worktree", "add", path]);
        assert!(!git::worktree_removal(&repo.root, path).unwrap().needs_force);
        git::run(path, &["update-index", flag, "a.txt"]).unwrap();
        assert!(!git::worktree_removal(&repo.root, path).unwrap().needs_force, "marked, but not edited");
        std::fs::write(format!("{path}/a.txt"), "private\n").unwrap();
        let removal = git::worktree_removal(&repo.root, path).unwrap();
        assert!(removal.needs_force && removal.text.contains("a.txt  (marked as unchanged)"), "{}", removal.text);
    }
}

#[test]
fn a_revert_never_deletes_a_submodule() {
    let (repo, _source, one, _) = with_submodule();
    // The submodule took the place of a file.
    repo.git(&["switch", "--orphan", "again"]);
    let _ = std::fs::remove_dir_all(repo.dir.path().join("sub"));
    commit_file(&repo.root, "sub", "file\n", "file");
    repo.git(&["rm", "sub"]);
    git::run(&repo.root, &["-c", "protocol.file.allow=always", "clone", "-q", &repo.git(&["config", "submodule.sub.url"]), "sub"]).unwrap();
    let inner = format!("{}/sub", repo.root);
    git::run(&inner, &["switch", "--detach", &one]).unwrap();
    repo.git(&["add", "sub"]);
    repo.git(&["commit", "-m", "now a submodule"]);
    let change = repo.git(&["rev-parse", "HEAD"]);
    repo.write("sub/unsaved", "unsaved\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Revert commit", &change, |_| {});
    assert_refused(&app, cx, "would delete the repository in sub");
    assert_eq!(repo.read("sub/unsaved"), "unsaved\n");
    // A revert that leaves the submodule alone still works.
    let other = commit_file(&repo.root, "other", "other\n", "other");
    refresh(&app, cx);
    confirm(&app, cx, "Revert commit", &other, |_| {});
    assert_ok(&app, cx);
    assert_eq!(repo.read("sub/unsaved"), "unsaved\n");
}

#[test]
fn taking_over_a_commit_never_deletes_a_submodule() {
    let (repo, _source, _, _) = with_submodule();
    let bare = add_origin(&repo);
    // Another clone replaces the submodule with a file.
    let other = colleague(&bare);
    let path = other.path().to_str().unwrap();
    git::run(path, &["rm", "sub"]).unwrap();
    let change = commit_file(path, "sub", "file\n", "now a file");
    git::run(path, &["push", "origin", "HEAD:topic"]).unwrap();
    repo.git(&["fetch", "origin", "topic:topic"]);
    commit_file(&repo.root, "mine", "mine\n", "mine");
    repo.write("sub/unsaved", "unsaved\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let refused = |cx: &mut TestAppContext| {
        assert_refused(&app, cx, "would delete the repository in sub");
        assert_eq!(repo.read("sub/unsaved"), "unsaved\n");
    };
    confirm(&app, cx, "Merge branch", "topic", |_| {});
    refused(cx);
    confirm(&app, cx, "Cherry-pick commit", &change, |_| {});
    refused(cx);
    git::run(path, &["push", "origin", "HEAD:main"]).unwrap();
    pull(&app, cx, PullMode::PullMerge);
    refused(cx);
    pull(&app, cx, PullMode::PullRebase);
    refused(cx);
}

#[test]
fn a_merge_that_git_refuses_keeps_a_hidden_edit() {
    let repo = hidden_edit();
    repo.write("b.txt", "shared\n");
    repo.git(&["switch", "topic"]);
    repo.git(&["update-index", "--no-assume-unchanged", "b.txt"]);
    commit_file(&repo.root, "b.txt", "theirs\n", "theirs");
    repo.git(&["switch", "main"]);
    repo.git(&["update-index", "--assume-unchanged", "b.txt"]);
    repo.write("b.txt", "private\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    confirm(&app, cx, "Merge branch", "topic", |_| {});
    assert_refused(&app, cx, "overwritten by merge");
    assert_eq!(repo.read("b.txt"), "private\n");
}

#[test]
fn going_on_with_a_rebase_never_replaces_an_ignored_file() {
    for (label, kind) in [("Continue Rebase", "--continue"), ("Skip commit", "--skip")] {
        let (repo, _) = started();
        commit_file(&repo.root, ".gitignore", "*.key\n", "ignore");
        repo.git(&["switch", "-c", "topic"]);
        commit_file(&repo.root, "a.txt", "topic\n", "topic");
        repo.write("my.key", "theirs\n");
        repo.git(&["add", "-f", "my.key"]);
        repo.git(&["commit", "-m", "key"]);
        repo.git(&["switch", "main"]);
        commit_file(&repo.root, "a.txt", "main\n", "main");
        repo.git(&["switch", "topic"]);
        let cx = &mut TestAppContext::single();
        let app = repo.open(cx);
        confirm(&app, cx, "Rebase onto branch", "main", |_| {});
        app.read_with(cx, |app, _| assert!(app.repo.has_conflicts(), "{}", app.notice));
        repo.write("a.txt", "both\n");
        repo.git(&["add", "a.txt"]);
        repo.write("my.key", "secret\n");
        refresh(&app, cx);
        act(&app, cx, |app| app.action(label, &["rebase", kind]));
        assert_refused(&app, cx, "ignored path my.key");
        assert_eq!(repo.read("my.key"), "secret\n");
        std::fs::remove_file(repo.dir.path().join("my.key")).unwrap();
        act(&app, cx, |app| app.action(label, &["rebase", kind]));
        assert_ok(&app, cx);
        assert_eq!(repo.read("my.key"), "theirs\n");
    }
}

#[test]
fn taking_a_side_never_deletes_the_folder_in_its_place() {
    let (repo, _) = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "a.txt", "topic\n", "topic");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "a.txt", "main\n", "main");
    assert!(git::run(&repo.root, &["merge", "topic"]).is_err());
    std::fs::remove_file(repo.dir.path().join("a.txt")).unwrap();
    mkdir(&repo, "a.txt");
    repo.write("a.txt/new", "new\n");
    for theirs in [false, true] {
        assert!(git::resolve_conflict_side(&repo.root, "a.txt", theirs).unwrap_err().contains("a.txt is now a folder"));
        assert_eq!(repo.read("a.txt/new"), "new\n");
    }
}

/// `sub` is a submodule with commits `one` and `two`, and is at `one`. Commit `two` has the file `my.key`.
/// The commit after HEAD, on `newer`, uses `two`.
fn with_submodule() -> (Fixture, Fixture, String, String) {
    let (source, _) = started();
    let one = commit_file(&source.root, ".gitignore", "*.key\n", "one");
    let (repo, _) = started();
    repo.git(&["config", "protocol.file.allow", "always"]);
    repo.git(&["-c", "protocol.file.allow=always", "submodule", "add", "--", &source.root, "sub"]);
    let sub = format!("{}/sub", repo.root);
    for (key, value) in [("user.name", "T"), ("user.email", "t@example.invalid"), ("protocol.file.allow", "always")] {
        git::run(&sub, &["config", key, value]).unwrap();
    }
    git::run(&sub, &["switch", "--detach"]).unwrap();
    git::run(&sub, &["branch", "-D", "main"]).unwrap();
    repo.git(&["commit", "-m", "sub"]);
    source.write("my.key", "theirs\n");
    source.git(&["add", "-f", "my.key"]);
    source.git(&["commit", "-m", "two"]);
    let two = source.git(&["rev-parse", "HEAD"]);
    repo.git(&["switch", "-c", "newer"]);
    repo.git(&["update-index", "--cacheinfo", &format!("160000,{two},sub")]);
    repo.git(&["commit", "-m", "newer"]);
    repo.git(&["switch", "main"]);
    (repo, source, one, two)
}

#[test]
fn updating_a_submodule_never_abandons_a_commit() {
    let (repo, _source, one, _) = with_submodule();
    let sub = format!("{}/sub", repo.root);
    let mine = commit_file(&sub, "mine", "mine\n", "mine");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let head = || git::head_sha(&sub).unwrap();
    confirm(&app, cx, "Update submodule", "sub", |_| {});
    assert_refused(&app, cx, "submodule sub was not updated");
    act(&app, cx, |app| app.action("Update submodules", &["submodule", "update", "--init", "--recursive"]));
    assert_refused(&app, cx, "on no branch");
    assert_eq!(head(), mine);
    // Unless the update merges.
    repo.git(&["config", "submodule.sub.update", "merge"]);
    confirm(&app, cx, "Update submodule", "sub", |_| {});
    assert_ok(&app, cx);
    assert_eq!(head(), mine);
    repo.git(&["config", "--unset", "submodule.sub.update"]);
    // A branch keeps the commit, and so does a commit in the outer repository.
    git::run(&sub, &["branch", "keep"]).unwrap();
    confirm(&app, cx, "Update submodule", "sub", |_| {});
    assert_ok(&app, cx);
    assert_eq!(head(), one);
    git::run(&sub, &["switch", "--detach", "keep"]).unwrap();
    git::run(&sub, &["branch", "-D", "keep"]).unwrap();
    repo.git(&["switch", "-c", "other"]);
    repo.git(&["commit", "-am", "mine"]);
    repo.git(&["switch", "main"]);
    refresh(&app, cx);
    confirm(&app, cx, "Update submodule", "sub", |_| {});
    assert_ok(&app, cx);
    assert_eq!(head(), one);
}

#[test]
fn updating_a_submodule_never_replaces_an_ignored_file() {
    let (repo, _source, one, two) = with_submodule();
    let sub = format!("{}/sub", repo.root);
    repo.write("sub/my.key", "secret\n");
    assert!(git::run(&sub, &["cat-file", "-e", &two]).is_err(), "not downloaded yet");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    // The update starts by itself after the checkout.
    confirm(&app, cx, "Checkout branch", "newer", |_| {});
    super::state_tests::finish_task(&app, cx);
    assert_refused(&app, cx, "Updating the submodule sub would overwrite the ignored path my.key");
    assert_eq!((repo.read("sub/my.key"), git::head_sha(&sub).unwrap()), ("secret\n".into(), one));
    std::fs::remove_file(format!("{sub}/my.key")).unwrap();
    confirm(&app, cx, "Update submodule", "sub", |_| {});
    assert_ok(&app, cx);
    assert_eq!((repo.read("sub/my.key"), git::head_sha(&sub).unwrap()), ("theirs\n".into(), two));
}

#[test]
fn updating_submodules_checks_the_ones_inside_them() {
    let (repo, _source, one, two) = with_submodule();
    let (outer, _) = started();
    repo.git(&["switch", "newer"]);
    outer.git(&["-c", "protocol.file.allow=always", "submodule", "add", "--", &repo.root, "mid"]);
    outer.git(&["config", "protocol.file.allow", "always"]);
    let mid = format!("{}/mid", outer.root);
    git::run(&mid, &["switch", "--detach", "HEAD~1"]).unwrap();
    git::run(&mid, &["-c", "protocol.file.allow=always", "submodule", "update", "--init"]).unwrap();
    let deep = format!("{mid}/sub");
    assert_eq!(git::head_sha(&deep).unwrap(), one);
    std::fs::write(format!("{deep}/my.key"), "secret\n").unwrap();
    git::run(&deep, &["config", "protocol.file.allow", "always"]).unwrap();
    let _ = git::run(&deep, &["fetch", "origin", &two]);
    let cx = &mut TestAppContext::single();
    let app = outer.open(cx);
    act(&app, cx, |app| app.action("Update submodules", &["submodule", "update", "--init", "--recursive"]));
    assert_refused(&app, cx, "Updating the submodule mid/sub would overwrite the ignored path my.key");
    assert_eq!(std::fs::read_to_string(format!("{deep}/my.key")).unwrap(), "secret\n");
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
