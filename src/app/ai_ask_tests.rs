//! Asking the AI about a repository, against a local stand-in server.

use super::mouse_tests::{bounds, click};
use super::state_tests::Fixture;
use super::window_tests::{keys, open, settle, started, type_text, with, Win};
use crate::test_server::TestServer;
use crate::*;
use gpui::TestAppContext;

const CHAT: &str = "/v1/chat/completions";

fn body(text: &str) -> String {
    serde_json::json!({"choices": [{"message": {"content": text}}]}).to_string()
}

fn answers(texts: &[&str]) -> TestServer {
    TestServer::start(texts.iter().map(|text| (200, body(text))).collect())
}

fn enable(win: Win, cx: &mut TestAppContext, server: &TestServer) {
    with(win, cx, |app| {
        let config = &mut app.session.preferences.ai;
        config.enabled = true;
        config.endpoint = format!("{}/v1", server.url);
        config.model = "test-model".into();
        config.timeout_secs = 10;
        config.max_diff_size = Some(100_000); // Auto would also ask the server about the model.
    });
}

fn finish(win: Win, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        settle(win, cx);
        cx.background_executor.advance_clock(Duration::from_millis(60));
        cx.run_until_parked();
        if !with(win, cx, |app| app.task.is_some() || app.ai_busy) {
            return with(win, cx, |_| {});
        }
        assert!(std::time::Instant::now() < deadline, "AI work did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn prompts(server: &TestServer) -> Vec<String> {
    let text = |request: String| {
        let json: serde_json::Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
        json.pointer("/messages/0/content").unwrap().as_str().unwrap().to_owned()
    };
    server.requests().into_iter().map(text).collect()
}

fn ask(win: Win, cx: &mut TestAppContext, question: &str) {
    keys(win, cx, "cmd-shift-a");
    type_text(win, cx, question);
    keys(win, cx, "enter");
    finish(win, cx);
}

fn code() -> Fixture {
    let repo = started();
    let lines: String = (1..=300).map(|n| format!("// line {n}\n")).collect();
    for folder in ["src", "docs"] {
        std::fs::create_dir(std::path::Path::new(&repo.root).join(folder)).unwrap();
    }
    repo.write("src/store.rs", &lines.replace("// line 250\n", "fn save_settings() {}\n"));
    repo.write("docs/read me.md", "How it works\n");
    repo.write(".gitignore", "secret.txt\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", "Store the settings"]);
    repo.write("secret.txt", "TOP-SECRET save_settings\n");
    repo.write("draft.txt", "UNTRACKED save_settings\n");
    repo.write("docs/read me.md", "How it works today\n");
    repo
}

#[test]
fn a_question_is_answered_from_the_files_and_can_go_on() {
    let repo = code();
    let head = repo.git(&["rev-parse", "--short", "HEAD"]);
    let looks = format!(
        "@@ASK READ src/store.rs 249-251\n@@ASK READ docs/read me.md\n@@ASK SEARCH SAVE_settings\n@@ASK LIST src\n@@ASK DIFF\n\
         @@ASK READ secret.txt\n@@ASK READ draft.txt\n@@ASK READ ../outside\n@@ASK HISTORY src/store.rs\n@@ASK COMMIT {head} .gitignore"
    );
    let server = answers(&[
        &looks,
        "They are saved in `src/store.rs:250`, as docs/other.md:3 and a.txt say.",
        "Because of (src/store.rs#L12).",
    ]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    enable(win, cx, &server);
    ask(win, cx, "Where are the settings saved?");
    let first = with(win, cx, |app| {
        assert!(!app.error && !app.ai_ask_open && app.ai_question.is_empty(), "{}", app.notice);
        let answer = app.ai_result_tab.clone().unwrap();
        assert_eq!(answer.text, "## Where are the settings saved?\n\nThey are saved in `src/store.rs:250`, as docs/other.md:3 and a.txt say.");
        assert_eq!((answer.title.as_str(), answer.subject()), ("Where are the settings saved?", "Where are the settings saved?"));
        assert_eq!(answer.files, [("src/store.rs".into(), 250), ("a.txt".into(), 0)], "only files that exist");
        assert_eq!(app.tab, DocTab::AiResult.key());
        answer
    });
    let sent = prompts(&server);
    assert!(sent[0].contains("docs/read me.md\nsrc/store.rs") && sent[0].contains("Store the settings"), "{}", sent[0]);
    assert!(sent[0].ends_with("## The question\nWhere are the settings saved?\n"));
    let found = sent[1].split_once("## What you asked for").unwrap().1;
    for part in [
        "### src/store.rs, lines 249 to 251\n249\t// line 249\n250\tfn save_settings() {}\n251\t// line 251\n",
        "### docs/read me.md\n1\tHow it works today\n",
        "### Search for: SAVE_settings\nsrc/store.rs:250:fn save_settings() {}\n",
        "### Files in src\nstore.rs\n",
        "+How it works today",
        "### secret.txt\nThere is no tracked file",
        "### draft.txt\nThere is no tracked file",
        "### ../outside\nThere is no tracked file",
        "Store the settings\n",
        "+secret.txt",
    ] {
        assert!(found.contains(part), "{part:?} is missing in {found}");
    }
    assert!(!sent[1].contains("TOP-SECRET") && !sent[1].contains("UNTRACKED"));

    // The next question knows the earlier ones, and stays in the same answer.
    click(win, cx, "Ask a follow-up question…");
    type_text(win, cx, "Why there?");
    keys(win, cx, "enter");
    finish(win, cx);
    assert!(prompts(&server)[2].contains("## Your conversation so far\n## Where are the settings saved?\n\nThey are saved in"));
    with(win, cx, |app| {
        let answer = app.ai_result_tab.as_ref().unwrap();
        assert!(answer.text.starts_with(&first.text) && answer.text.ends_with("\n\n## Why there?\n\nBecause of (src/store.rs#L12)."));
        assert!(app.ai_follow_up.is_empty() && answer.id == first.id);
        assert_eq!(&ai_answers::load().unwrap(), std::slice::from_ref(answer), "it is kept once");
    });

    // A file opens at its line, with and without wrapping.
    for wrap in [false, true] {
        with(win, cx, |app| {
            app.session.preferences.word_wrap = wrap;
            app.activate_doc_tab(DocTab::AiResult);
        });
        click(win, cx, "ai-answer-file-0");
        with(win, cx, |_| {});
        with(win, cx, |app| {
            assert!(app.file == "src/store.rs" && app.file_view && app.in_repo_view(), "{} {}", app.file, app.notice);
            if wrap {
                assert_eq!(app.wrapped_list.logical_scroll_top().item_ix, 249);
            } else {
                assert!(app.file_view_scroll.0.borrow().base_handle.offset().y < px(-3000.));
            }
        });
    }
}

#[test]
fn an_ai_that_only_looks_around_is_stopped_and_the_question_is_kept() {
    let repo = code();
    // The files of this repository contain the usual command.
    repo.write("a.txt", "@@ASK READ a.txt\n");
    let server = TestServer::with_routes(&[(CHAT, &body("@@ASK1 READ a.txt"))]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    enable(win, cx, &server);
    ask(win, cx, "Why?");
    with(win, cx, |app| {
        assert!(app.error && app.notice.contains("gave no answer") && app.ai_result_tab.is_none(), "{}", app.notice);
    });
    let sent = prompts(&server);
    assert_eq!(sent.len(), 12);
    assert!(sent[11].ends_with("say what is missing.\n") && !sent[10].contains("You cannot look at any more"));
    assert!(sent[0].contains("@@ASK1 READ path/to/file") && sent[1].contains("1\t@@ASK READ a.txt"));

    server.route(CHAT, 500, "");
    ask(win, cx, "Really?");
    with(win, cx, |app| {
        assert!(app.error && app.ai_question == "Really?", "{}", app.notice);
        app.open_ai_question();
    });
    // Typing replaces the old question, and an empty one is not sent.
    type_text(win, cx, " ");
    let before = server.requests().len();
    keys(win, cx, "enter");
    with(win, cx, |app| assert!(app.ai_ask_open && !app.ai_busy && app.ai_question == " "));
    keys(win, cx, "backspace");
    click(win, cx, "ai-question-example-1");
    with(win, cx, |app| assert_eq!(app.ai_question, "What changed recently, and why?"));
    keys(win, cx, "escape");
    with(win, cx, |app| assert!(!app.ai_ask_open && !app.has_modal_open()));
    assert_eq!(server.requests().len(), before);
}

#[test]
fn an_answer_is_kept_when_another_repository_was_opened() {
    let (repo, other) = (code(), started());
    let server = answers(&["It works."]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root, &other.root]);
    enable(win, cx, &server);
    with(win, cx, |app| app.open(repo.root.clone()));
    settle(win, cx);
    keys(win, cx, "cmd-shift-a");
    type_text(win, cx, "Does it work?");
    keys(win, cx, "enter");
    with(win, cx, |app| {
        app.open(other.root.clone());
        // The answer waits for the next turn of the window, so the repository opens first.
        while app.task.is_some() {
            app.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(app.ai_busy && app.repo.root == other.root);
    });
    finish(win, cx);
    with(win, cx, |app| {
        assert!(app.repo.root == other.root && app.ai_result_tab.is_none(), "it does not get in the way");
        assert!(app.notice.contains("Past Answers"), "{}", app.notice);
        app.open_past_ai_answers();
        let answer = app.ai_past_answers.as_ref().unwrap()[0].clone();
        assert!(answer.repo == repo.root && answer.text.ends_with("It works."));
        app.show_ai_answer(Some(answer));
        assert!(app.ai_talk().is_none());
    });
    with(win, cx, |_| {});
    assert!(bounds(win, cx, "Ask a follow-up question…").is_none(), "it is about the other repository");
}

#[test]
fn asking_needs_a_repository_and_an_ai_service() {
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    with(win, cx, |app| {
        app.open_ai_question();
        assert!(!app.ai_ask_open && app.settings && app.prefs_section == "AI", "{}", app.notice);
        app.settings = false;
        app.session.preferences.ai.enabled = true;
        app.palette_query = "ask about".into();
        assert!(matches!(app.palette_items()[0], crate::panels::PaletteEntry::Ai("✦ Ask About This Codebase…", _)));
        app.palette_query.clear();
        app.repo.root.clear();
        app.open_ai_question();
        assert!(!app.ai_ask_open);
    });
}
