//! What the app shows for files in commits, stashes, comparisons, history, and blame.

use super::action_tests::{act, assert_ok, assert_refused, started, Ui};
use super::state_tests::{refresh, Fixture};
use crate::*;
use git::ops_tests::commit_file;
use gpui::TestAppContext;

fn index_of(app: &App, id: &str) -> usize {
    app.repo.commits.iter().position(|commit| commit.id == id).unwrap()
}

fn contents(app: &App) -> &str {
    app.file_contents.as_ref().expect("a file view").as_ref().expect("readable contents")
}

/// The first bytes of a PNG with this size, enough for the preview card.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    bytes
}

fn write_bytes(repo: &Fixture, path: &str, bytes: &[u8]) {
    std::fs::write(repo.dir.path().join(path), bytes).unwrap();
}

/// Git quotes this name in its output.
const OLD_NAME: &str = "alt \"nämé\"\t[1].txt";

/// A file that was created, renamed, and then changed.
fn renamed() -> (Fixture, [String; 3], Ui, TestAppContext) {
    let repo = Fixture::new();
    let text: String = (0..9).map(|n| format!("line {n}\n")).collect();
    let created = commit_file(&repo.root, OLD_NAME, &text, "Create");
    repo.git(&["mv", OLD_NAME, "new.txt"]);
    repo.git(&["commit", "-m", "Rename"]);
    let moved = repo.git(&["rev-parse", "HEAD"]);
    let changed = commit_file(&repo.root, "new.txt", &format!("{text}last\n"), "Change");
    let mut cx = TestAppContext::single();
    let app = repo.open(&mut cx);
    act(&app, &mut cx, |app| {
        app.select_commit(0);
        app.select_file("new.txt".into(), false);
    });
    (repo, [created, moved, changed], app, cx)
}

#[test]
fn file_history_shows_versions_from_before_a_rename() {
    let (_repo, [created, moved, changed], app, mut cx) = renamed();
    act(&app, &mut cx, |app| {
        app.open_file_history();
        let shas: Vec<_> = app.file_history_state.as_ref().unwrap().entries.iter().map(|entry| entry.sha.clone()).collect();
        assert_eq!(shas, [changed, moved, created.clone()]);
        app.select_file_history_commit(2);
        assert!(app.diff.contains("+line 0"), "{:?} {}", app.file_contents, app.diff);
        app.show_selected_file();
        assert!(contents(app).starts_with("line 0\n") && !contents(app).contains("last"));
        app.toggle_blame();
        let blame = app.blame_lines.as_ref().unwrap().as_ref().unwrap();
        assert!(blame.len() == 9 && blame.iter().all(|line| line.sha == created));
        // The file keeps its present name for everything else.
        assert_eq!(app.file, "new.txt");
        app.open_file_history();
        assert!(app.diff.contains("+last"));
    });
}

#[test]
fn blame_leads_to_a_commit_from_before_a_rename() {
    let (_repo, [created, ..], app, mut cx) = renamed();
    act(&app, &mut cx, |app| {
        app.toggle_blame();
        assert_eq!(app.blame_lines.as_ref().unwrap().as_ref().unwrap()[0].sha, created);
        app.jump_to_blame_commit(&created);
        assert_eq!(app.file_history_state.as_ref().unwrap().selected_idx, 2);
        assert!(app.blame_lines.is_none() && app.diff.contains("+line 0"), "{}", app.diff);
    });
}

#[test]
fn closing_the_history_brings_the_selected_version_back() {
    let (repo, _) = started();
    commit_file(&repo.root, "a.txt", "two\n", "two");
    repo.write("a.txt", "three\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.select_file("a.txt".into(), false);
        app.show_selected_file();
        assert_eq!(contents(app), "three\n");
        app.open_file_history();
        assert_eq!(contents(app), "two\n");
        app.select_file_history_commit(1);
        assert_eq!(contents(app), "one\n");
        app.open_file_history();
        assert!(app.file_history_state.is_none());
        assert_eq!(contents(app), "three\n", "the working copy is selected again");
        assert!(app.diff.contains("+three"));
    });
}

#[test]
fn stashes_show_their_own_files_and_line_counts() {
    let (repo, first) = started();
    commit_file(&repo.root, "a.txt", "one\ntwo\nthree\nfour\n", "long");
    repo.write("a.txt", "one\ntwo\nthree\nfour\nstashed\n");
    repo.write("new [1].txt", "fresh\nlines\n");
    write_bytes(&repo, "pic.png", &png(3, 4));
    repo.git(&["stash", "push", "--include-untracked", "-m", "mine"]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.select_commit(0);
        assert_eq!(app.commit_file_stats.get("a.txt"), Some(&(3, 0)));
        app.select_stash("stash@{0}");
        assert_eq!(app.commit_files, ["a.txt", "new [1].txt", "pic.png"]);
        assert_eq!(app.commit_file_stats.get("a.txt"), Some(&(1, 0)), "not those of the commit");
        assert_eq!(app.commit_file_stats.get("new [1].txt"), Some(&(2, 0)));

        app.select_file("a.txt".into(), false);
        assert!(app.diff.contains("+stashed") && !app.diff.contains("+two"));
        app.show_selected_file();
        assert!(contents(app).ends_with("stashed\n"));
        app.toggle_blame();
        assert_eq!(app.blame_lines.as_ref().unwrap().as_ref().unwrap().len(), 5);
        app.open_file_history();
        assert_eq!(app.file_history_state.as_ref().unwrap().entries.last().unwrap().sha, first);
        app.show_selected_file();
        assert_eq!(contents(app), "one\ntwo\nthree\nfour\n", "the history, not the stash");

        app.select_file("new [1].txt".into(), false);
        assert!(app.diff.contains("+fresh"));
        app.show_selected_file();
        assert_eq!(contents(app), "fresh\nlines\n");
        app.toggle_blame();
        assert!(app.blame_lines.as_ref().unwrap().as_ref().unwrap_err().contains("untracked files in a stash"));

        app.select_file("pic.png".into(), false);
        let info = app.binary_file.as_ref().unwrap();
        assert!(info.is_image && info.preview_path.is_some() && info.old_preview_path.is_none());
        assert_eq!((info.old_size, info.new_size, info.new_dims), (None, Some(33), Some((3, 4))));
        app.show_selected_file();
        assert_eq!(app.binary_file.as_ref().unwrap().new_dims, Some((3, 4)));
        app.toggle_blame();
        assert!(app.blame_lines.as_ref().unwrap().as_ref().unwrap_err().contains("binary"));
        app.select_stash("stash@{7}");
    });
    assert_refused(&app, cx, "stash is unavailable");
}

#[test]
fn image_previews_show_the_versions_being_compared() {
    let repo = Fixture::new();
    for size in 1..=3 {
        write_bytes(&repo, "pic.png", &png(size, size));
        repo.git(&["add", "."]);
        repo.git(&["commit", "-m", &format!("size {size}")]);
    }
    write_bytes(&repo, "pic.png", &png(4, 4));
    repo.git(&["add", "."]);
    write_bytes(&repo, "pic.png", &png(5, 5));
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    let sizes = |app: &App| {
        let info = app.binary_file.as_ref().unwrap();
        assert!(info.is_image);
        (info.old_dims.map(|(width, _)| width), info.new_dims.map(|(width, _)| width))
    };
    act(&app, cx, |app| {
        app.select_file("pic.png".into(), false);
        assert_eq!(sizes(app), (Some(4), Some(5)), "not staged");
        app.show_selected_file();
        assert_eq!(sizes(app), (Some(4), Some(5)));
        app.select_file("pic.png".into(), true);
        assert_eq!(sizes(app), (Some(3), Some(4)), "staged");
        app.select_commit(1);
        app.select_file("pic.png".into(), false);
        assert_eq!(sizes(app), (Some(1), Some(2)), "one commit");
        app.select_commit(2);
        app.select_file("pic.png".into(), false);
        assert_eq!(sizes(app), (None, Some(1)), "the first commit");
        // Both click orders compare the older commit with the newer one.
        for (first, second) in [(0, 2), (2, 0)] {
            app.select_commit(first);
            app.toggle_compare_commit(second);
            app.select_file("pic.png".into(), false);
            assert_eq!(sizes(app), (Some(1), Some(3)), "compare {first} with {second}");
            app.show_selected_file();
            assert_eq!(sizes(app), (Some(1), Some(3)), "file view of {first} and {second}");
        }
    });
}

#[test]
fn comparisons_show_the_newer_file_in_either_order() {
    let (repo, first) = started();
    commit_file(&repo.root, "a.txt", "two\n", "two");
    let third = commit_file(&repo.root, "a.txt", "three\n", "three");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        for (from, to) in [(&first, &third), (&third, &first)] {
            app.select_commit(index_of(app, from));
            app.toggle_compare_commit(index_of(app, to));
            app.select_file("a.txt".into(), false);
            assert!(app.diff.contains("-one") && app.diff.contains("+three"), "{}", app.diff);
            app.show_selected_file();
            assert_eq!(contents(app), "three\n");
            app.toggle_blame();
            assert_eq!(app.blame_lines.as_ref().unwrap().as_ref().unwrap()[0].sha, third);
        }
    });
}

#[test]
fn a_new_repository_explains_what_is_missing() {
    let repo = Fixture::new();
    repo.write("a.txt", "one\n");
    write_bytes(&repo, "data.bin", &[0, 1, 2]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.select_file("a.txt".into(), false);
        assert!(app.diff.contains("+one"));
        app.open_file_history();
        assert!(app.file_history_state.is_none() && app.notice.contains("No commit history yet"));
        app.toggle_blame();
        assert!(app.blame_lines.as_ref().unwrap().as_ref().unwrap_err().contains("before the first commit"));
        app.select_file("data.bin".into(), false);
        let info = app.binary_file.as_ref().unwrap();
        assert_eq!((info.old_size, info.new_size, info.is_image), (None, Some(3), false));
    });
    assert_ok(&app, cx);
}

#[test]
fn large_and_vanished_files_are_reported() {
    let (repo, _) = started();
    repo.write("big.txt", &"0123456789abcde\n".repeat(400_000));
    repo.write("gone.txt", "x\n");
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.select_file("big.txt".into(), false);
        assert!(app.diff.contains("too large to display"), "{:.80}", app.diff);
        app.show_selected_file();
        assert!(app.file_contents.as_ref().unwrap().as_ref().unwrap_err().contains("external editor"));
        app.select_file("gone.txt".into(), false);
        std::fs::remove_file(repo.dir.path().join("gone.txt")).unwrap();
        assert!(app.current_action_diff().is_err());
        app.show_selected_file();
        assert!(app.file_contents.as_ref().unwrap().is_err());
    });
}

#[test]
fn empty_folders_are_kept_with_a_placeholder() {
    let (repo, _) = started();
    for folder in ["empty", "other", "third"] {
        std::fs::create_dir(repo.dir.path().join(folder)).unwrap();
    }
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.repo.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["empty/", "other/", "third/"]);
    });
    act(&app, cx, |app| {
        app.select_file("empty/".into(), false);
        assert!(app.diff.is_empty() && app.binary_file.is_none());
        app.create_gitkeep_in_dir("empty/", false);
    });
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["status", "--porcelain"]), "?? empty/");
    act(&app, cx, |app| app.create_gitkeep_in_dir("empty/", true));
    assert_refused(&app, cx, "no longer an empty directory");
    act(&app, cx, |app| app.create_gitkeep_in_dir("other/", true));
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "other/.gitkeep");
    act(&app, cx, App::stage_all_changes_with_empty_dirs);
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "empty/.gitkeep\nother/.gitkeep\nthird/.gitkeep");
}

#[test]
fn compare_with_head_explains_every_outcome() {
    let (repo, first) = started();
    repo.git(&["branch", "old"]);
    repo.git(&["branch", "same"]);
    repo.git(&["commit", "--allow-empty", "-m", "empty"]);
    let second = commit_file(&repo.root, "a.txt", "two\n", "two");
    repo.git(&["branch", "-f", "same", &second]);
    let cx = &mut TestAppContext::single();
    let app = repo.open(cx);
    act(&app, cx, |app| {
        app.compare_ref_with_head("refs/heads/same");
        assert!(!app.error && app.notice.contains("same commit as HEAD"));
        app.compare_ref_with_head("refs/heads/old");
        assert_eq!((app.selected, app.compare_commit), (Some(0), Some(2)));
        assert_eq!(app.commit_files, ["a.txt"]);
        app.compare_ref_with_head("refs/heads/missing");
        assert!(app.error);
        app.compare_commit_with_working_dir(&second);
        assert!(app.dialog.take().unwrap().value.contains("No differences"));
        repo.write("a.txt", "edited\n");
        app.compare_commit_with_working_dir(&first);
        assert!(app.dialog.take().unwrap().value.contains("a.txt"));
        // A commit that is not loaded falls back to a summary.
        app.repo.commits.truncate(1);
        app.repo.has_more_commits = true;
        app.compare_ref_with_head("refs/heads/old");
        assert!(app.dialog.take().unwrap().value.contains("Diff summary"));
        app.select_parent(&first);
        assert!(app.error && app.notice.contains("Load older commits"));
        app.repo.has_more_commits = false;
        app.select_parent(&first);
        assert!(app.notice.contains("unavailable"));
    });
    refresh(&app, cx);
    act(&app, cx, |app| app.select_parent(&first));
    app.read_with(cx, |app, _| assert_eq!(app.selected, Some(2)));
}
