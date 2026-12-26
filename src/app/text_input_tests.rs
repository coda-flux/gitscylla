//! What the system's text input does to the fields and the terminal: composing, accents, dictation, and the emoji picker.

#[cfg(unix)]
use super::panel_tests::{add_terminal, received, recorder};
use super::window_tests::{keys, open, settle, started, type_text, with, Win};
use crate::*;
use gpui::{Bounds, EntityInputHandler, KeyDownEvent, Keystroke, Pixels, TestAppContext, VisualTestContext, Window};
use std::ops::Range;

/// Calls the app the way the system does, then draws the result.
fn system<R>(win: Win, cx: &mut TestAppContext, run: impl FnOnce(&mut App, &mut Window, &mut Context<App>) -> R) -> R {
    let result = win.update(cx, run).unwrap();
    cx.run_until_parked();
    result
}

fn compose(win: Win, cx: &mut TestAppContext, text: &str) {
    let end = text.encode_utf16().count();
    system(win, cx, |app, window, cx| app.replace_and_mark_text_in_range(None, text, Some(end..end), window, cx));
}

fn insert(win: Win, cx: &mut TestAppContext, range: Option<Range<usize>>, text: &str) {
    system(win, cx, |app, window, cx| app.replace_text_in_range(range, text, window, cx));
}

fn marked(win: Win, cx: &mut TestAppContext) -> Option<Range<usize>> {
    system(win, cx, |app, window, cx| app.marked_text_range(window, cx))
}

fn selected(win: Win, cx: &mut TestAppContext) -> Option<Range<usize>> {
    system(win, cx, |app, window, cx| app.selected_text_range(false, window, cx)).map(|s| s.range)
}

fn spot(win: Win, cx: &mut TestAppContext, range: Range<usize>) -> Option<Bounds<Pixels>> {
    system(win, cx, |app, window, cx| app.bounds_for_range(range, Bounds::default(), window, cx))
}

fn edit(win: Win, cx: &mut TestAppContext, field: Field) {
    with(win, cx, |app| {
        app.editing = Some(field);
        app.cursor = app.field_text(field).map_or(0, str::len);
        app.selection_anchor = app.cursor;
    });
    cx.run_until_parked();
}

fn text(win: Win, cx: &mut TestAppContext, field: Field) -> String {
    with(win, cx, |app| app.field_text(field).unwrap().to_string())
}

/// A key that repeats because it is held down. The system does nothing with it here.
fn hold(win: Win, cx: &mut TestAppContext, key: &str) {
    let keystroke = Keystroke { key: key.into(), key_char: Some(key.into()), modifiers: Default::default() };
    VisualTestContext::from_window(win.into(), cx).simulate_event(KeyDownEvent { keystroke, is_held: true });
}

#[test]
fn composed_text_replaces_itself_until_it_is_final() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    edit(win, cx, Field::Summary);
    type_text(win, cx, "🎉 é ");
    for (step, range) in [("k", 5..6), ("か", 5..6), ("かn", 5..7), ("漢字", 5..7)] {
        compose(win, cx, step);
        assert_eq!(text(win, cx, Field::Summary), format!("🎉 é {step}"));
        assert_eq!(marked(win, cx), Some(range));
        assert_eq!(selected(win, cx), marked(win, cx).map(|range| range.end..range.end));
    }
    insert(win, cx, None, "漢字");
    assert_eq!((text(win, cx, Field::Summary).as_str(), marked(win, cx)), ("🎉 é 漢字", None));

    // Cancelling removes only what was composed, and ending it again removes nothing more.
    compose(win, cx, "x");
    compose(win, cx, "");
    assert_eq!((text(win, cx, Field::Summary).as_str(), marked(win, cx)), ("🎉 é 漢字", None));
    keys(win, cx, "cmd-a");
    insert(win, cx, None, "");
    compose(win, cx, "");
    assert_eq!(text(win, cx, Field::Summary), "🎉 é 漢字");

    // Composing replaces a selection. Leaving it unfinished keeps the text.
    compose(win, cx, "ñ");
    system(win, cx, |app, window, cx| app.unmark_text(window, cx));
    assert_eq!((text(win, cx, Field::Summary).as_str(), marked(win, cx)), ("ñ", None));

    // The part being chosen is selected within what is composed.
    system(win, cx, |app, window, cx| app.replace_and_mark_text_in_range(None, "🎉ab", Some(2..3), window, cx));
    assert_eq!((marked(win, cx), selected(win, cx)), (Some(1..5), Some(3..4)));
}

#[test]
fn accents_and_expanders_replace_the_text_they_name() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    edit(win, cx, Field::Summary);
    type_text(win, cx, "🎉 cafe sig");
    insert(win, cx, Some(6..7), "é");
    assert_eq!((text(win, cx, Field::Summary).as_str(), selected(win, cx)), ("🎉 café sig", Some(7..7)));
    let (found, exact) = system(win, cx, |app, window, cx| {
        let mut exact = None;
        (app.text_for_range(1..99, &mut exact, window, cx), exact)
    });
    // The first half of the emoji cannot be split off.
    assert_eq!((found.as_deref(), exact), (Some(" café sig"), Some(2..11)));

    // One-line fields stay on one line, and control characters are never typed.
    insert(win, cx, Some(8..11), "a\r\nb\nc\u{7}");
    assert_eq!(text(win, cx, Field::Summary), "🎉 café a b c");
    insert(win, cx, None, "\u{1}");
    assert_eq!(text(win, cx, Field::Summary), "🎉 café a b c");
    edit(win, cx, Field::Description);
    insert(win, cx, None, "a\r\nb\u{7}");
    assert_eq!(text(win, cx, Field::Description), "a\nb");
}

#[test]
fn each_key_types_once_and_shortcuts_type_nothing() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    keys(win, cx, "x");
    insert(win, cx, None, "nowhere");
    assert_eq!((selected(win, cx), marked(win, cx)), (None, None));
    edit(win, cx, Field::Summary);
    type_text(win, cx, "one");
    keys(win, cx, "tab");
    type_text(win, cx, "two");
    keys(win, cx, "enter backspace enter");
    type_text(win, cx, "x");
    assert_eq!(text(win, cx, Field::Summary), "one");
    assert_eq!(text(win, cx, Field::Description), "two\nx");

    // A dialog's own field gets the text, and a menu over a field gets none of it.
    with(win, cx, |app| app.dialog("Create branch", ""));
    cx.run_until_parked();
    type_text(win, cx, "topic");
    compose(win, cx, "é");
    assert_eq!(text(win, cx, Field::Value), "topicé");
    keys(win, cx, "escape");
    edit(win, cx, Field::Summary);
    win.update(cx, |app, window, cx| {
        app.shortcuts_open = true;
        app.replace_text_in_range(None, "hidden", window, cx);
        app.shortcuts_open = false;
    })
    .unwrap();
    assert_eq!(text(win, cx, Field::Summary), "one");
}

#[test]
fn held_keys_repeat_in_code_and_offer_accents_elsewhere() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    edit(win, cx, Field::Summary);
    hold(win, cx, "e");
    assert_eq!(text(win, cx, Field::Summary), "");
    with(win, cx, |app| app.open_file_editor("a.txt".into()));
    settle(win, cx);
    edit(win, cx, Field::FileEditor);
    hold(win, cx, "e");
    hold(win, cx, "e");
    assert_eq!(text(win, cx, Field::FileEditor), "one\nee");
}

#[test]
fn composing_in_the_editor_is_one_undo_step() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| app.open_file_editor("a.txt".into()));
    settle(win, cx);
    edit(win, cx, Field::FileEditor);
    for step in ["k", "か", "漢"] {
        compose(win, cx, step);
    }
    insert(win, cx, None, "漢");
    type_text(win, cx, "!");
    assert_eq!(text(win, cx, Field::FileEditor), "one\n漢!");
    assert!(with(win, cx, |app| app.file_editor.as_ref().unwrap().dirty));
    keys(win, cx, "cmd-z");
    assert_eq!(text(win, cx, Field::FileEditor), "one\n漢");
    // A cancelled composition leaves nothing to undo.
    compose(win, cx, "x");
    compose(win, cx, "");
    keys(win, cx, "cmd-z");
    assert_eq!(text(win, cx, Field::FileEditor), "one\n");
    assert!(!with(win, cx, |app| app.file_editor.as_ref().unwrap().dirty));
}

#[test]
fn a_composition_ends_when_its_field_changes() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    edit(win, cx, Field::Summary);
    compose(win, cx, "abc");
    with(win, cx, |app| app.summary = "new text".into());
    assert_eq!(marked(win, cx), None);
    edit(win, cx, Field::Summary);
    insert(win, cx, None, "!");
    assert_eq!(text(win, cx, Field::Summary), "new text!");

    compose(win, cx, "é");
    edit(win, cx, Field::Description);
    edit(win, cx, Field::Summary);
    assert_eq!(marked(win, cx), None, "leaving the field ended it");
    edit(win, cx, Field::Description);
    assert_eq!(marked(win, cx), None);
    insert(win, cx, None, "d");
    edit(win, cx, Field::Summary);
    assert_eq!(marked(win, cx), None, "it does not start again");
    assert_eq!((text(win, cx, Field::Summary), text(win, cx, Field::Description)), ("new text!é".into(), "d".into()));
}

#[test]
fn hidden_secrets_are_never_given_to_the_system() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    let read = |cx: &mut TestAppContext| {
        let found = system(win, cx, |app, window, cx| app.text_for_range(0..99, &mut None, window, cx));
        // Its place is known, so pop-ups still open beside it.
        assert!(spot(win, cx, 0..0).is_some());
        found
    };
    with(win, cx, |app| app.dialog("Git Credentials", "alice"));
    cx.run_until_parked();
    edit(win, cx, Field::Extra);
    insert(win, cx, None, "s3cret🎉");
    assert_eq!((text(win, cx, Field::Extra).as_str(), read(cx)), ("s3cret🎉", None));
    with(win, cx, |app| app.dialog.as_mut().unwrap().show_password = true);
    cx.run_until_parked();
    assert_eq!(read(cx).as_deref(), Some("s3cret🎉"));
    keys(win, cx, "escape");

    with(win, cx, |app| {
        app.open_preferences();
        app.gitlab_account.token_input = "glpat-1".into();
        app.github_account.token_input = "ghp-1".into();
        app.session.preferences.ai.api_key = "sk-1".into();
    });
    for field in [Field::AiApiKey, Field::GitLabToken, Field::GitHubToken] {
        with(win, cx, |app| app.editing = Some(field));
        let found = system(win, cx, |app, window, cx| app.text_for_range(0..99, &mut None, window, cx));
        assert_eq!(found, None);
    }
}

#[test]
fn popups_open_beside_the_text() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    edit(win, cx, Field::Summary);
    let empty = spot(win, cx, 0..0).unwrap();
    assert!(empty.origin.x > px(900.) && empty.size.height > px(8.), "{empty:?}");
    type_text(win, cx, "🎉 wide");
    let (first, last) = (spot(win, cx, 0..0).unwrap(), spot(win, cx, 7..7).unwrap());
    assert!(last.origin.x > first.origin.x + px(20.), "{first:?} {last:?}");
    let hit = system(win, cx, |app, window, cx| {
        app.character_index_for_point(point(last.origin.x + px(1.), last.origin.y + px(4.)), window, cx)
    });
    assert_eq!(hit, Some(7));
    // A field that is not on screen has no place.
    edit(win, cx, Field::GrepQuery);
    assert_eq!(spot(win, cx, 0..0), None);
}

#[cfg(unix)]
#[test]
fn the_shell_only_sees_finished_text() {
    let repo = started();
    let tools = tempfile::tempdir().unwrap();
    let (program, log) = recorder(tools.path(), "one");
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    add_terminal(win, cx, &program, "one");
    let before = spot(win, cx, 0..0).unwrap();
    compose(win, cx, "か");
    compose(win, cx, "漢字");
    assert_eq!((marked(win, cx), selected(win, cx)), (Some(0..2), Some(2..2)));
    assert_eq!(with(win, cx, |app| app.terminal_composition()).as_deref(), Some("漢字"));
    assert!(spot(win, cx, 0..0).unwrap().origin.x > before.origin.x, "the text is drawn before the cursor");
    insert(win, cx, None, "漢字");
    type_text(win, cx, "ok");
    hold(win, cx, "z");
    hold(win, cx, "z");
    // Cancelled text never arrives, and text left unfinished does.
    compose(win, cx, "no");
    compose(win, cx, "");
    compose(win, cx, "é");
    system(win, cx, |app, window, cx| app.unmark_text(window, cx));
    insert(win, cx, None, "\n");
    received(cx, &log, "漢字okzzé\r".as_bytes());
    assert_eq!(marked(win, cx), None);
}
