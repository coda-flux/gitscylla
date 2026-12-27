//! Restoring an old version of a file, and showing changes in an external diff tool.
//! The diff tool is always a small script set in the test repository.

use super::action_tests::{act, assert_ok, assert_refused, confirm, started, Ui};
use super::state_tests::{finish_task, refresh, Fixture};
use super::window_tests;
use crate::*;
use git::ops_tests::commit_file;
use gpui::TestAppContext;

fn restore(app: &Ui, cx: &mut TestAppContext, path: &str, version: &str) {
    confirm(app, cx, "Restore file version", path, |dialog| dialog.extra = version.into());
}

fn mkdir(repo: &Fixture, path: &str) {
    std::fs::create_dir_all(repo.dir.path().join(path)).unwrap();
}

#[test]
fn restoring_replaces_only_the_chosen_file_exactly() {
    let (repo, _) = started();
    let odd = " [a]*é.txt";
    std::fs::write(repo.dir.path().join(odd), b"old\r\n\xff\0").unwrap();
    repo.write("a.txt", "one\n");
    repo.write("b.txt", "one\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-m", "old"]);
    let old = repo.git(&["rev-parse", "HEAD"]);
    repo.write(odd, "new\n");
    repo.write("b.txt", "two\n");
    repo.git(&["commit", "-am", "new"]);
    let head = repo.git(&["rev-parse", "HEAD"]);
    repo.write("a.txt", "staged\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", "edited\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    restore(&app, cx, odd, &old);
    assert_ok(&app, cx);
    assert_eq!(std::fs::read(repo.dir.path().join(odd)).unwrap(), b"old\r\n\xff\0");
    assert_eq!((repo.read("a.txt"), repo.read("b.txt")), ("edited\n".into(), "two\n".into()));
    assert_eq!(repo.git(&["show", ":a.txt"]), "staged");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
    // It is an ordinary staged change, so it can be taken back.
    restore(&app, cx, odd, &head);
    assert_eq!(repo.read(odd), "new\n");
    assert_eq!(repo.git(&["status", "--porcelain"]), "MM a.txt");
}

#[test]
fn restoring_brings_back_deleted_files() {
    let (repo, _) = started();
    mkdir(&repo, "lib");
    let old = commit_file(&repo.root, "lib/gone.txt", "gone\n", "add");
    repo.git(&["rm", "lib/gone.txt"]);
    repo.git(&["commit", "-m", "remove"]);
    let removed = repo.git(&["rev-parse", "HEAD"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    restore(&app, cx, "lib/gone.txt", &removed);
    assert_refused(&app, cx, "does not exist in this version");
    restore(&app, cx, "lib/gone.txt", &old);
    assert_ok(&app, cx);
    assert_eq!(repo.read("lib/gone.txt"), "gone\n");
}

#[test]
fn the_preview_names_everything_a_restore_replaces() {
    let (repo, first) = started();
    repo.git(&["rm", "a.txt"]);
    commit_file(&repo.root, ".gitignore", "a.txt\n", "ignore");
    repo.write("a.txt", "private\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        app.dialog("Restore file version", "a.txt");
        let dialog = app.dialog.as_mut().unwrap();
        dialog.extra = first.clone();
        assert!(dialog.preview.as_ref().unwrap().as_ref().unwrap().contains("Ignored "), "{:?}", dialog.preview);
        assert!(dialog.preview.as_ref().unwrap().as_ref().unwrap().contains("will be replaced"));
        app.dialog = None;
    });
    repo.write(".gitignore", "");
    app.update(cx, |app, _| {
        app.dialog("Restore file version", "a.txt");
        app.dialog.as_mut().unwrap().extra = first;
    });
    repo.git(&["add", "a.txt"]);
    act(&app, cx, |app| app.confirm_dialog());
    assert_refused(&app, cx, "preview changed");
    assert_eq!(repo.read("a.txt"), "private\n");
}

/// On macOS and Windows, `Lib/Readme.md` and `lib/README.md` are one file.
#[test]
fn the_preview_names_a_file_whose_capitals_differ() {
    let (repo, _) = started();
    mkdir(&repo, "Lib");
    let old = commit_file(&repo.root, "Lib/Readme.md", "old\n", "add");
    if !repo.dir.path().join("lib/README.md").exists() {
        return; // This disk tells them apart.
    }
    repo.git(&["rm", "Lib/Readme.md"]);
    mkdir(&repo, "lib");
    commit_file(&repo.root, "lib/README.md", "new\n", "rename");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let preview = |cx: &mut TestAppContext| {
        app.update(cx, |app, _| {
            app.dialog("Restore file version", "Lib/Readme.md");
            let mut dialog = app.dialog.take().unwrap();
            dialog.extra = old.clone();
            dialog.preview.unwrap().unwrap()
        })
    };
    assert_eq!(preview(cx).trim(), "The file has no uncommitted changes.");
    repo.write("lib/README.md", "unsaved\n");
    let shown = preview(cx);
    assert!(shown.contains("will be replaced") && shown.contains("Unstaged    lib/README.md"), "{shown}");
    repo.git(&["rm", "--cached", "lib/README.md"]);
    let shown = preview(cx);
    assert!(shown.contains("Untracked    lib/README.md"), "{shown}");
}

#[test]
fn restoring_never_deletes_what_took_the_place_of_the_file_or_its_folder() {
    let (repo, _) = started();
    mkdir(&repo, "lib/deep");
    let old = commit_file(&repo.root, "lib/deep/x.txt", "x\n", "add");
    repo.git(&["rm", "-r", "a.txt", "lib"]);
    mkdir(&repo, "a.txt");
    repo.write("a.txt/tracked", "tracked\n");
    repo.write("lib", "now a file\n");
    repo.write(".gitignore", "*.key\n");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-m", "swap"]);
    repo.write("a.txt/my.key", "secret\n");
    repo.write("a.txt/draft", "draft\n");
    repo.write("lib", "edited\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let before = repo.git(&["status", "--porcelain", "-uall"]);
    restore(&app, cx, "a.txt", &old);
    assert_refused(&app, cx, "a.txt is now a folder");
    restore(&app, cx, "lib/deep/x.txt", &old);
    assert_refused(&app, cx, "lib is no longer a folder");
    assert_eq!(repo.git(&["status", "--porcelain", "-uall"]), before);
    assert_eq!((repo.read("a.txt/my.key"), repo.read("a.txt/draft"), repo.read("lib")), ("secret\n".into(), "draft\n".into(), "edited\n".into()));

    #[cfg(unix)]
    {
        std::fs::remove_file(repo.dir.path().join("lib")).unwrap();
        std::os::unix::fs::symlink("a.txt", repo.dir.path().join("lib")).unwrap();
        refresh(&app, cx);
        restore(&app, cx, "lib/deep/x.txt", &old);
        assert_refused(&app, cx, "lib is no longer a folder");
        assert!(repo.dir.path().join("lib").is_symlink());
    }
}

#[test]
fn the_restore_button_uses_the_version_on_screen() {
    let (repo, _) = started();
    let second = commit_file(&repo.root, "a.txt", "two\n", "two");
    commit_file(&repo.root, "a.txt", "three\n", "three");
    commit_file(&repo.root, "a.txt", "four\n", "four");
    let cx = &mut TestAppContext::single();
    let win = window_tests::open(cx, &[&repo.root]);
    window_tests::with(win, cx, |app| {
        app.select_commit(1);
        app.select_file("a.txt".into(), false);
        app.open_file_history();
        app.select_file_history_commit(1);
    });
    cx.run_until_parked();
    super::mouse_tests::click(win, cx, "restore-file-ver");
    let (kind, path, version) = super::mouse_tests::dialog(win, cx);
    assert_eq!((kind.as_str(), path.as_str(), version), ("Restore file version", "a.txt", second));
    super::mouse_tests::click(win, cx, "confirm");
    window_tests::settle(win, cx);
    assert_eq!(repo.read("a.txt"), "two\n");
}

#[test]
fn a_version_from_before_a_rename_is_restored_under_the_current_name() {
    let (repo, first) = started();
    let new = "lib/b [1],é.txt";
    mkdir(&repo, "lib");
    repo.git(&["mv", "a.txt", new]);
    repo.git(&["commit", "-m", "move"]);
    commit_file(&repo.root, new, "one\ntwo\n", "two");
    commit_file(&repo.root, "a.txt", "unrelated\n", "reused name");
    repo.write(new, "edited\n");
    let cx = &mut TestAppContext::single();
    let win = window_tests::open(cx, &[&repo.root]);
    window_tests::with(win, cx, |app| {
        app.working_tree();
        app.select_file(new.into(), false);
        app.open_file_history();
        let index = app.file_history_state.as_ref().unwrap().entries.iter().position(|entry| entry.sha == first).unwrap();
        app.select_file_history_commit(index);
        assert_eq!(app.active_file_path(), "a.txt");
    });
    cx.run_until_parked();
    super::mouse_tests::click(win, cx, "restore-file-ver");
    let (kind, path, version) = super::mouse_tests::dialog(win, cx);
    assert_eq!((kind.as_str(), path.as_str(), version), ("Restore file version", new, first));
    super::mouse_tests::click(win, cx, "confirm");
    window_tests::settle(win, cx);
    window_tests::with(win, cx, |app| assert!(!app.error, "{}", app.notice));
    assert_eq!((repo.read(new), repo.read("a.txt")), ("one\n".into(), "unrelated\n".into()));
    assert_eq!(repo.git(&["-c", "core.quotepath=false", "status", "--porcelain", "-z"]), format!("M  {new}\0"));
    window_tests::with(win, cx, |app| app.perform_undo());
    window_tests::settle(win, cx);
    assert_eq!(repo.read(new), "edited\n");
    assert_eq!(repo.git(&["-c", "core.quotepath=false", "status", "--porcelain", "-z"]).trim(), format!("M {new}\0"));
}

/// The staged entry with its flags, the status, and the file itself.
fn file_state(repo: &Fixture, path: &str) -> (String, String, String) {
    let full = repo.dir.path().join(path);
    let file = match full.symlink_metadata() {
        Err(_) => "missing".into(),
        Ok(found) if found.is_symlink() => format!("link {:?}", std::fs::read_link(&full)),
        Ok(found) => format!("{:?} {:?}", found.permissions(), std::fs::read(&full).unwrap()),
    };
    (repo.git(&["ls-files", "--stage", "--", path]), repo.git(&["status", "--porcelain", "--ignored"]), file)
}

#[cfg(unix)]
#[test]
fn undoing_a_restore_brings_back_everything_it_replaced() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let path = "lib/x.txt";
    type Change = fn(&Fixture);
    let cases: [(&str, Change); 8] = [
        ("clean", |_| {}),
        ("staged and edited", |repo| {
            repo.write("lib/x.txt", "staged\n");
            repo.git(&["add", "."]);
            std::fs::write(repo.dir.path().join("lib/x.txt"), b"raw\r\n\xff\0").unwrap();
        }),
        ("permissions", |repo| {
            let full = repo.dir.path().join("lib/x.txt");
            std::fs::set_permissions(full, std::fs::Permissions::from_mode(0o750)).unwrap();
        }),
        ("deleted", |repo| {
            repo.git(&["rm", "lib/x.txt"]);
        }),
        ("deleted but not staged", |repo| std::fs::remove_file(repo.dir.path().join("lib/x.txt")).unwrap()),
        ("untracked", |repo| {
            repo.git(&["rm", "--cached", "lib/x.txt"]);
            repo.git(&["commit", "-m", "untrack"]);
        }),
        ("only announced", |repo| {
            repo.git(&["rm", "--cached", "lib/x.txt"]);
            repo.git(&["commit", "-m", "untrack"]);
            repo.git(&["add", "-N", "lib/x.txt"]);
        }),
        ("a link", |repo| {
            let full = repo.dir.path().join("lib/x.txt");
            std::fs::remove_file(&full).unwrap();
            symlink("../a.txt", full).unwrap();
        }),
    ];
    for (name, change) in cases {
        let (repo, _) = started();
        mkdir(&repo, "lib");
        let old = commit_file(&repo.root, path, "old\n", "old");
        commit_file(&repo.root, path, "new\n", "new");
        change(&repo);
        // Unrelated work stays as it is.
        repo.write("a.txt", "staged\n");
        repo.git(&["add", "a.txt"]);
        repo.write("a.txt", "edited\n");
        let cx = &mut TestAppContext::single();
        let app = repo.open(cx);
        let before = file_state(&repo, path);
        restore(&app, cx, path, &old);
        assert_ok(&app, cx);
        let after = file_state(&repo, path);
        assert_eq!(repo.read(path), "old\n");
        for _ in 0..2 {
            act(&app, cx, App::perform_undo);
            assert_ok(&app, cx);
            assert_eq!(file_state(&repo, path), before, "{name}");
            act(&app, cx, App::perform_redo);
            assert_ok(&app, cx);
            assert_eq!(file_state(&repo, path), after, "{name}");
        }
        assert_eq!((repo.git(&["show", ":a.txt"]), repo.read("a.txt")), ("staged".into(), "edited\n".into()));
    }
}

#[test]
fn undoing_a_restore_never_replaces_newer_work() {
    let (repo, old) = started();
    commit_file(&repo.root, "a.txt", "two\n", "two");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let edits: [fn(&Fixture); 2] = [
        |repo| repo.write("a.txt", "newer\n"),
        |repo| {
            repo.write("a.txt", "newer\n");
            repo.git(&["add", "a.txt"]);
            repo.write("a.txt", "one\n");
        },
    ];
    for edit in edits {
        repo.git(&["reset", "--hard"]);
        restore(&app, cx, "a.txt", &old);
        edit(&repo);
        let before = file_state(&repo, "a.txt");
        let entries = app.read_with(cx, |app, _| app.undo_stack.len());
        act(&app, cx, App::perform_undo);
        assert_refused(&app, cx, "a.txt has changed since. Undo Restore file was skipped");
        assert_eq!(file_state(&repo, "a.txt"), before);
        app.read_with(cx, |app, _| assert_eq!(app.undo_stack.len(), entries - 1, "earlier actions stay reachable"));
    }
}

#[test]
fn a_restore_can_be_undone_after_undoing_its_commit() {
    let (repo, old) = started();
    let head = commit_file(&repo.root, "a.txt", "two\n", "two");
    repo.write("a.txt", "edited\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    restore(&app, cx, "a.txt", &old);
    act(&app, cx, |app| app.action("Commit", &["commit", "-m", "Back to one"]));
    assert_ok(&app, cx);
    for _ in 0..2 {
        act(&app, cx, App::perform_undo);
        assert_ok(&app, cx);
    }
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
    assert_eq!((repo.read("a.txt"), repo.git(&["show", ":a.txt"])), ("edited\n".into(), "two".into()));
    // A restore that changes nothing is not something to undo.
    repo.git(&["checkout", "a.txt"]);
    let entries = app.read_with(cx, |app, _| app.undo_stack.len());
    restore(&app, cx, "a.txt", &head);
    app.read_with(cx, |app, _| assert_eq!(app.undo_stack.len(), entries));
}

/// Sets a diff tool that notes both sides in `log`.
fn with_tool(repo: &Fixture, app: &Ui, cx: &mut TestAppContext, log: &std::path::Path) {
    repo.git(&["config", "diff.tool", "note"]);
    let command = format!("printf '%s|%s|%s\\n' \"$(cat \"$LOCAL\")\" \"$(cat \"$REMOTE\")\" \"$MERGED\" >> '{}'", log.display());
    repo.git(&["config", "difftool.note.cmd", &command]);
    app.update(cx, |app, _| app.session.preferences.external_diff_tool = "Git Config Default".into());
}

fn finish_diffs(app: &Ui, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while app.update(cx, |app, _| {
        app.poll();
        !app.external_diffs.is_empty()
    }) {
        assert!(std::time::Instant::now() < deadline, "the diff tool did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_external_tool_gets_the_two_versions_on_screen() {
    let (repo, _) = started();
    commit_file(&repo.root, "a.txt", "two\n", "two");
    repo.git(&["mv", "a.txt", "b [1].txt"]);
    repo.git(&["commit", "-m", "move"]);
    let path = "b [1].txt";
    commit_file(&repo.root, path, "three\n", "three");
    repo.write(path, "stashed\n");
    repo.git(&["stash"]);
    repo.write(path, "staged\n");
    repo.git(&["add", "."]);
    repo.write(path, "edited\n");
    repo.write("new.txt", "new\n");
    let out = tempfile::tempdir().unwrap();
    let log = out.path().join("log");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    with_tool(&repo, &app, cx, &log);
    let shown = |cx: &mut TestAppContext, show: &dyn Fn(&mut App)| {
        let _ = std::fs::remove_file(&log);
        act(&app, cx, |app| show(app));
        app.update(cx, |app, _| {
            app.open_external_diff();
            assert!(app.task.is_none(), "the app stays usable");
        });
        finish_diffs(&app, cx);
        assert_ok(&app, cx);
        std::fs::read_to_string(&log).unwrap_or_default()
    };
    let wip = |staged: bool| move |app: &mut App| {
        app.working_tree();
        app.select_file("b [1].txt".into(), staged);
    };
    assert_eq!(shown(cx, &wip(false)), format!("staged|edited|{path}\n"));
    assert_eq!(shown(cx, &wip(true)), format!("three|staged|{path}\n"));
    let commit = |index: usize, file: &'static str| move |app: &mut App| {
        app.select_commit(index);
        app.select_file(file.into(), false);
    };
    assert_eq!(shown(cx, &commit(0, "b [1].txt")), format!("two|three|{path}\n"));
    assert_eq!(shown(cx, &commit(3, "a.txt")), "|one|a.txt\n", "the first commit");
    // The third commit is from before the move, so the file is new.
    for (first, second, older) in [(0, 1, "two"), (1, 0, "two"), (0, 2, ""), (2, 0, "")] {
        assert_eq!(
            shown(cx, &|app: &mut App| {
                app.select_commit(first);
                app.compare_commit = Some(second);
                app.select_file("b [1].txt".into(), false);
            }),
            format!("{older}|three|{path}\n"),
        );
    }
    assert_eq!(
        shown(cx, &|app: &mut App| {
            app.compare_commit = None;
            app.select_stash("stash@{0}");
            app.select_file("b [1].txt".into(), false);
        }),
        format!("three|stashed|{path}\n"),
    );
    // Versions from before the move are found under the old name.
    assert_eq!(
        shown(cx, &|app: &mut App| {
            app.select_commit(0);
            app.select_file("b [1].txt".into(), false);
            app.open_file_history();
            app.select_file_history_commit(2);
        }),
        "one|two|a.txt\n",
    );
    act(&app, cx, |app| {
        app.working_tree();
        app.select_file("new.txt".into(), false);
        app.open_external_diff();
        assert!(app.external_diffs.is_empty());
    });
    assert_refused(&app, cx, "isn't tracking");
}

#[test]
fn an_open_diff_tool_does_not_block_git_and_failures_are_shown() {
    let (repo, _) = started();
    repo.write("a.txt", "two\n");
    let out = tempfile::tempdir().unwrap();
    let close = out.path().join("close");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    with_tool(&repo, &app, cx, &out.path().join("log"));
    let wait = format!("for i in $(seq 200); do test -e '{}' && break; sleep 0.05; done", close.display());
    repo.git(&["config", "difftool.note.cmd", &wait]);
    act(&app, cx, |app| {
        app.select_file("a.txt".into(), false);
        app.open_external_diff();
        app.action("Stage file", &["add", "--", "a.txt"]);
        assert!(app.task.is_some());
    });
    finish_task(&app, cx);
    assert_eq!(repo.git(&["status", "--porcelain"]), "M  a.txt");
    app.read_with(cx, |app, _| assert_eq!(app.external_diffs.len(), 1, "the tool is still open"));
    std::fs::write(close, "").unwrap();
    finish_diffs(&app, cx);

    // Without a named tool, Git would look for another one that is installed.
    repo.git(&["config", "difftool.meld.path", "/missing/meld"]);
    repo.write("a.txt", "three\n");
    refresh(&app, cx);
    app.update(cx, |app, _| {
        app.session.preferences.external_diff_tool = "Meld".into();
        app.select_file("a.txt".into(), false);
        app.open_external_diff();
    });
    finish_diffs(&app, cx);
    assert_refused(&app, cx, "External diff failed");
}
