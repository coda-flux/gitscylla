//! Drafts, comparisons, empty folders, and the remaining keyboard shortcuts, in a real window.

use super::mouse_tests::with_origin;
use super::window_tests::{keys, open, settle, started, type_text, with, Win};
use crate::*;
use git::ops_tests::commit_file;
use gpui::TestAppContext;

fn act(win: Win, cx: &mut TestAppContext, run: impl FnOnce(&mut App)) {
    with(win, cx, |app| {
        app.error = false;
        run(app);
    });
    settle(win, cx);
}

#[test]
fn a_commit_template_never_replaces_what_was_typed() {
    let repo = started();
    repo.write(".git/template", "# Say what changed\nTicket: \n\nWhy:\n# end\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let draft = |cx: &mut TestAppContext| with(win, cx, |app| (app.summary.clone(), app.description.clone()));
    act(win, cx, App::load_commit_template);
    with(win, cx, |app| assert!(app.notice.contains("No commit.template"), "{}", app.notice));
    repo.git(&["config", "commit.template", ".git/template"]);
    act(win, cx, App::load_commit_template);
    assert_eq!(draft(cx), ("Ticket:".into(), "Why:".into()));
    // Loading it again changes nothing, and neither does typing first.
    for (summary, description) in [("Fix login", ""), ("", "Half a page of notes")] {
        act(win, cx, |app| {
            (app.summary, app.description) = (summary.into(), description.into());
            app.load_commit_template();
        });
        assert_eq!(draft(cx), (summary.into(), description.into()));
        with(win, cx, |app| assert!(app.error, "{}", app.notice));
    }
}

#[test]
fn an_empty_folder_can_be_kept() {
    let repo = started();
    for folder in ["one", "two"] {
        std::fs::create_dir(repo.dir.path().join(folder)).unwrap();
    }
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.create_gitkeep_in_dir("one/", true));
    with(win, cx, |app| assert!(!app.error && app.file == "one/.gitkeep" && app.staged_diff, "{}", app.notice));
    act(win, cx, |app| app.create_gitkeep_in_dir("two/", false));
    with(win, cx, |app| assert!(!app.error && app.file == "two/.gitkeep" && !app.staged_diff, "{}", app.notice));
    assert_eq!(repo.git(&["status", "--porcelain", "-uall"]), "A  one/.gitkeep\n?? two/.gitkeep");
    // A folder that is no longer empty is left alone.
    act(win, cx, |app| app.create_gitkeep_in_dir("two/", true));
    with(win, cx, |app| assert!(app.error));
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "one/.gitkeep");
}

#[test]
fn comparing_with_head_shows_what_head_added() {
    let repo = started();
    let first = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["branch", "old"]);
    commit_file(&repo.root, "a.txt", "newer\n", "second");
    commit_file(&repo.root, "b.txt", "b\n", "third");
    repo.write("a.txt", "stashed\n");
    repo.git(&["stash"]);
    // A personal setting must not change what is shown.
    repo.git(&["config", "diff.noprefix", "true"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.select_stash("stash@{0}"));
    act(win, cx, |app| app.compare_ref_with_head("refs/heads/old"));
    act(win, cx, |app| {
        assert_eq!(app.commit_files, ["a.txt", "b.txt"]);
        app.select_file("a.txt".into(), false);
    });
    with(win, cx, |app| {
        assert!(app.diff.contains("+newer") && !app.diff.contains("stashed"), "{}", app.diff);
        assert!(app.comparison_list.item_count() > 0);
    });
    keys(win, cx, "escape escape");
    with(win, cx, |app| assert!(app.compare_commit.is_none() && app.selected == Some(0)));
    act(win, cx, |app| app.compare_ref_with_head("refs/heads/main"));
    with(win, cx, |app| assert!(app.compare_commit.is_none() && app.notice.contains("same commit"), "{}", app.notice));
    // A commit outside the loaded history still gets a summary.
    act(win, cx, |app| {
        app.repo.commits.retain(|commit| commit.id != first);
        app.compare_ref_with_head("refs/heads/old");
        let dialog = app.dialog.as_ref().unwrap();
        assert!(dialog.value.contains("a.txt") && dialog.value.contains("b.txt"), "{}", dialog.value);
    });
}

#[test]
fn every_file_of_a_commit_can_be_listed() {
    let repo = started();
    commit_file(&repo.root, "b.txt", "b\n", "second");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| {
        app.toggle_all_commit_files();
        assert!(!app.show_all_commit_files, "nothing is selected");
        app.select_commit(0);
        assert_eq!(app.commit_files, ["b.txt"]);
        app.toggle_all_commit_files();
        assert_eq!(app.all_commit_files.as_deref().unwrap(), ["a.txt", "b.txt"]);
        app.toggle_all_commit_files();
        assert!(!app.show_all_commit_files);
        app.toggle_all_commit_files();
        app.select_commit(1);
        assert!(!app.show_all_commit_files && app.all_commit_files.is_none(), "the list belongs to one commit");
    });
}

#[test]
fn file_history_moves_with_the_arrow_keys() {
    let repo = started();
    for text in ["two", "three"] {
        commit_file(&repo.root, "a.txt", &format!("{text}\n"), text);
    }
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.select_commit(0));
    act(win, cx, |app| app.select_file("a.txt".into(), false));
    act(win, cx, App::open_file_history);
    let shown = |cx: &mut TestAppContext| {
        with(win, cx, |app| (app.file_history_state.as_ref().unwrap().selected_idx, app.diff.contains("+two")))
    };
    assert_eq!(shown(cx), (0, false));
    for (key, expected) in [("up", (0, false)), ("down", (1, true)), ("down down down", (2, false)), ("up", (1, true))] {
        keys(win, cx, key);
        assert_eq!(shown(cx), expected, "{key}");
    }
    keys(win, cx, "escape");
    with(win, cx, |app| assert!(app.file_history_state.is_none()));
}

#[test]
fn shortcuts_act_on_the_repository() {
    let (repo, _bare) = with_origin();
    repo.write("a.txt", "edited\n");
    repo.write("new.txt", "n\n");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    keys(win, cx, "cmd-shift-s");
    settle(win, cx);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "a.txt\nnew.txt");
    keys(win, cx, "cmd-shift-u");
    settle(win, cx);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
    assert_eq!(repo.read("a.txt"), "edited\n");
    keys(win, cx, "cmd-l");
    with(win, cx, |app| assert!(app.fetch.is_some() && app.task.is_none()));
    settle(win, cx);

    let look = |cx: &mut TestAppContext| {
        with(win, cx, |app| (app.sidebar_collapsed, app.inspector_collapsed, app.session.preferences.zoom_percent))
    };
    let start = look(cx);
    keys(win, cx, "cmd-j cmd-k cmd-=");
    assert_eq!(look(cx), (!start.0, !start.1, start.2 + 10));
    keys(win, cx, "cmd-\\ cmd-k cmd-- cmd--");
    assert_eq!(look(cx), (start.0, start.1, start.2 - 10));
    keys(win, cx, "cmd-0");
    assert_eq!(look(cx).2, 100);

    // Typing the same keys in a message only types.
    with(win, cx, |app| {
        app.editing = Some(Field::Summary);
        (app.cursor, app.selection_anchor) = (0, 0);
    });
    type_text(win, cx, "jk");
    keys(win, cx, "cmd-j cmd-k cmd-n cmd-1");
    with(win, cx, |app| assert!(app.summary == "jk" && app.dialog.is_none()));
    assert_eq!((look(cx).0, look(cx).1), (start.0, start.1));
}

#[test]
fn closing_a_file_keeps_unsaved_edits() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.action("Create branch", &["switch", "-c", "work"]));
    with(win, cx, |app| {
        assert_eq!(app.undo_stack.len(), 1);
        app.open_file_editor("a.txt".into());
        app.editing = Some(Field::FileEditor);
        (app.cursor, app.selection_anchor) = (0, 0);
    });
    type_text(win, cx, "mine ");
    let text = |cx: &mut TestAppContext| with(win, cx, |app| app.file_editor.as_ref().map(|editor| editor.text.clone()));
    let edited = text(cx).unwrap();
    assert!(edited.starts_with("mine "));
    keys(win, cx, "cmd-w");
    assert_eq!(text(cx).as_ref(), Some(&edited), "closing asks first");
    keys(win, cx, "escape");
    with(win, cx, |app| assert!(app.dialog.is_none() && app.editing.is_none()));
    // Undo and redo work on the text here, not on the repository.
    keys(win, cx, "cmd-z cmd-z cmd-z cmd-z cmd-z");
    settle(win, cx);
    assert_ne!(text(cx).as_ref(), Some(&edited));
    assert_eq!(repo.git(&["branch", "--show-current"]), "work");
    keys(win, cx, "cmd-y cmd-y cmd-y cmd-shift-z cmd-shift-z");
    assert_eq!(text(cx).as_ref(), Some(&edited));
    keys(win, cx, "cmd-s");
    settle(win, cx);
    assert_eq!(repo.read("a.txt"), edited);
    keys(win, cx, "cmd-w");
    with(win, cx, |app| assert!(app.file_editor.is_none() && app.file.is_empty(), "{}", app.notice));
}

#[test]
fn undo_leaves_the_repository_alone_during_a_merge_resolution() {
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "a.txt", "theirs\n", "theirs");
    repo.git(&["switch", "main"]);
    commit_file(&repo.root, "a.txt", "ours\n", "ours");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    act(win, cx, |app| app.action("Create branch", &["switch", "-c", "work"]));
    assert!(git::run(&repo.root, &["merge", "topic"]).is_err());
    act(win, cx, |app| app.start("Refresh", app.repo.root.clone(), vec![], true));
    act(win, cx, |app| app.resolve_file("a.txt".into()));
    // A click on a choice leaves no field active. Undo still belongs to the result.
    let result = |cx: &mut TestAppContext| with(win, cx, |app| app.merge.as_ref().map(|edit| (edit.text.clone(), edit.resolved_hunks())).unwrap());
    let start = result(cx);
    with(win, cx, |app| {
        app.editing = None;
        app.merge.as_mut().unwrap().set_hunk_choice(0, git::HunkChoice::Ours);
    });
    assert_eq!(result(cx), ("ours\n".into(), 1));
    keys(win, cx, "cmd-z");
    assert_eq!(result(cx), start);
    keys(win, cx, "cmd-shift-z");
    assert_eq!(result(cx), ("ours\n".into(), 1));
    keys(win, cx, "cmd-z cmd-z cmd-z cmd-z cmd-y cmd-y cmd-y cmd-y");
    assert_eq!(result(cx), ("ours\n".into(), 1));
    with(win, cx, |app| assert!(app.task.is_none(), "{}", app.notice));
    assert_eq!(repo.git(&["branch", "--show-current"]), "work");
}

#[test]
fn undo_brings_back_text_in_every_field() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let edit = |cx: &mut TestAppContext, field| {
        with(win, cx, |app| {
            app.editing = Some(field);
            app.cursor = app.field_text(field).unwrap().len();
            app.selection_anchor = app.cursor;
        });
    };
    let text = |cx: &mut TestAppContext, field| with(win, cx, |app| app.field_text(field).unwrap().to_owned());
    edit(cx, Field::Description);
    type_text(win, cx, "why");
    keys(win, cx, "enter");
    type_text(win, cx, "so");
    // Everything is replaced by one key.
    keys(win, cx, "cmd-a");
    type_text(win, cx, "x");
    assert_eq!(text(cx, Field::Description), "x");
    keys(win, cx, "cmd-z");
    assert_eq!(text(cx, Field::Description), "why\nso");
    keys(win, cx, "cmd-z cmd-z cmd-z");
    assert_eq!(text(cx, Field::Description), "why");
    keys(win, cx, "cmd-y cmd-shift-z cmd-shift-z cmd-y cmd-y");
    assert_eq!(text(cx, Field::Description), "x");
    // New text ends what could be redone.
    keys(win, cx, "cmd-z");
    type_text(win, cx, "!");
    keys(win, cx, "cmd-shift-z");
    assert_eq!(text(cx, Field::Description), "why\nso!");

    // Another field, or a text that the app put there, never gets these steps.
    edit(cx, Field::Summary);
    keys(win, cx, "cmd-z");
    assert_eq!((text(cx, Field::Summary), text(cx, Field::Description)), (String::new(), "why\nso!".into()));
    type_text(win, cx, "mine");
    keys(win, cx, "cmd-z");
    assert_eq!(text(cx, Field::Summary), "min");
    with(win, cx, |app| app.summary = "from the AI".into());
    keys(win, cx, "cmd-z");
    assert_eq!(text(cx, Field::Summary), "from the AI");

    // Passwords are not kept.
    with(win, cx, |app| app.session.preferences.ai.api_key.clear());
    edit(cx, Field::AiApiKey);
    with(win, cx, |app| {
        app.replace_text(Field::AiApiKey, 0..0, "secret", true);
        assert!(app.text_history.as_ref().is_none_or(|(field, _)| *field != Field::AiApiKey));
    });
}

#[cfg(unix)]
#[test]
fn a_message_typed_while_a_commit_runs_is_kept_for_the_next_one() {
    use std::os::unix::fs::PermissionsExt;
    let repo = started();
    let hook = repo.dir.path().join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    // The hook ends when the test has typed.
    std::fs::write(&hook, "#!/bin/sh\nfor i in $(seq 1000); do [ -e typed ] && exit 0; sleep 0.01; done; exit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    repo.write("a.txt", "changed\n");
    repo.git(&["add", "a.txt"]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        (app.summary, app.description) = ("First".into(), "Because".into());
        app.execute_commit();
        assert!(app.task.is_some(), "{}", app.notice);
        app.summary = "Second".into();
    });
    repo.write("typed", "");
    settle(win, cx);
    assert_eq!(repo.git(&["log", "-1", "--format=%s %b"]), "First Because");
    with(win, cx, |app| assert_eq!((app.summary.as_str(), app.description.as_str()), ("Second", "")));
}
