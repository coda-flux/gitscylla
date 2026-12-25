//! The AI Log: what it records from each kind of service, and its panel.

use super::ai_action_tests::silent_server;
use super::mouse_tests::{bounds, click};
use super::window_tests::{keys, open, started, type_text, with, Win};
use crate::ai::AiProvider;
use crate::ai_log::{Entry, State};
use crate::test_server::TestServer;
use crate::*;
use gpui::TestAppContext;
use std::io::Write;

const CHAT: &str = "/v1/chat/completions";
const CLAUDE: &str = "/v1/messages";

fn config(url: &str, provider: AiProvider, model: &str) -> ai::AiConfig {
    ai::AiConfig {
        enabled: true,
        provider,
        endpoint: format!("{url}/v1"),
        model: model.into(),
        api_key: "very-secret-key".into(),
        timeout_secs: 10,
        ..Default::default()
    }
}

/// Finds the request with this prompt, since other tests also use the log.
fn entry(prompt: &str) -> Entry {
    ai_log::entries().into_iter().rev().find(|entry| entry.prompt == prompt).unwrap_or_else(|| panic!("{prompt} is not in the log"))
}

fn sent(server: &TestServer) -> Vec<serde_json::Value> {
    server.requests().iter().map(|request| serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap()).collect()
}

fn wait(what: &str, done: impl Fn() -> bool) {
    let end = std::time::Instant::now() + Duration::from_secs(8);
    while !done() {
        assert!(std::time::Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn streamed_thinking_and_replies_are_recorded_apart() {
    let _turn = ai_log::test_turn();
    let server = TestServer::with_routes(&[
        (CHAT, "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Look at \"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"reasoning_content\":\"the diff é\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"All good\"}}]}\n\ndata: [DONE]\n\n"),
        (CLAUDE, "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Weigh both\"}}\n\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Take ours\"}}\n\n"),
    ]);
    ai_log::set_title("Explaining commit abc…");
    ai::call_ai(&config(&server.url, AiProvider::OpenAiCompatible, "local-model"), "log: chat", None).unwrap();
    let log = entry("log: chat");
    assert_eq!((log.thinking.as_str(), log.reply.as_str(), log.state), ("Look at the diff é", "All good", State::Done));
    assert_eq!((log.title.as_str(), log.service.as_str()), ("Explaining commit abc", "Ollama / Custom · local-model"));
    assert!(log.time.len() == 8 && log.error.is_empty());

    ai::call_ai(&config(&server.url, AiProvider::Anthropic, "claude-opus-5-6"), "log: claude", None).unwrap();
    let log = entry("log: claude");
    assert_eq!((log.thinking.as_str(), log.reply.as_str()), ("Weigh both", "Take ours"));
    assert!(server.requests().iter().all(|request| request.contains("very-secret-key")), "the key was sent");
    assert!(!format!("{:?}", ai_log::entries()).contains("very-secret-key"), "but it is not in the log");
}

#[test]
fn thinking_in_whole_replies_is_recorded_and_kept_out_of_the_answer() {
    let _turn = ai_log::test_turn();
    let google = "/v1/models/gemini-x:generateContent";
    let server = TestServer::with_routes(&[
        (CHAT, r#"{"choices":[{"message":{"reasoning":"Hm","content":"Yes"}}]}"#),
        (CLAUDE, r#"{"content":[{"type":"thinking","thinking":"One"},{"type":"text","text":"Two"}]}"#),
        (google, r#"{"candidates":[{"content":{"parts":[{"text":"A plan","thought":true},{"text":"The answer"}]}}]}"#),
    ]);
    for (provider, model, prompt, thinking, answer) in [
        (AiProvider::OpenRouter, "m", "log: whole chat", "Hm", "Yes"),
        (AiProvider::Anthropic, "claude-sonnet-4-6", "log: whole claude", "One", "Two"),
        (AiProvider::Google, "gemini-x", "log: gemini", "A plan", "The answer"),
    ] {
        assert_eq!(ai::call_ai(&config(&server.url, provider, model), prompt, None).unwrap(), answer);
        assert_eq!(entry(prompt).thinking, thinking);
        assert_eq!(entry(prompt).reply, answer);
    }
    assert!(sent(&server)[1].get("thinking").is_none(), "this model would think more, and cost more, if asked");
}

#[test]
fn a_model_that_refuses_to_show_its_thinking_is_asked_without_it() {
    let refuse = || (400, r#"{"error":{"message":"thinking is not supported"}}"#.to_string());
    let server = TestServer::start(vec![refuse(), (200, r#"{"content":[{"text":"OK"}]}"#.into())]);
    assert_eq!(ai::call_ai(&config(&server.url, AiProvider::Anthropic, "claude-haiku-5-5"), "log: refuse", None).unwrap(), "OK");
    let requests = sent(&server);
    assert_eq!(requests[0]["thinking"], serde_json::json!({"type": "adaptive", "display": "summarized"}));
    assert!(requests[1].get("thinking").is_none());

    let server = TestServer::start(vec![refuse(), (200, r#"{"candidates":[{"content":{"parts":[{"text":"OK"}]}}]}"#.into())]);
    assert_eq!(ai::call_ai(&config(&server.url, AiProvider::Google, "old"), "log: refuse", None).unwrap(), "OK");
    assert!(sent(&server)[1]["generationConfig"].get("thinkingConfig").is_none());

    // Other errors are not tried again.
    let server = TestServer::with_routes(&[]);
    server.route(CLAUDE, 429, "{}");
    ai::call_ai(&config(&server.url, AiProvider::Anthropic, "claude-opus-5-6"), "log: refuse", None).unwrap_err();
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn failed_and_cancelled_requests_say_so() {
    let _turn = ai_log::test_turn();
    let server = TestServer::with_routes(&[]);
    server.route(CHAT, 500, "{}");
    let error = ai::call_ai(&config(&server.url, AiProvider::OpenAi, "m"), "log: failure", None).unwrap_err();
    let log = entry("log: failure");
    assert_eq!((log.state, log.error), (State::Failed, error));

    let (url, asks, _drops) = silent_server();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = stop.clone();
    let cfg = ai::AiConfig { endpoint: url, ..config("", AiProvider::OpenAiCompatible, "m") };
    let worker = std::thread::spawn(move || {
        ai::stop_when(flag);
        ai::call_ai(&cfg, "log: cancel", None)
    });
    asks.recv_timeout(Duration::from_secs(8)).unwrap();
    assert_eq!(entry("log: cancel").state, State::Running);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    worker.join().unwrap().unwrap_err();
    assert_eq!(entry("log: cancel").state, State::Cancelled);
}

#[cfg(unix)]
#[test]
fn what_a_coding_agent_reports_counts_as_its_thinking() {
    use std::os::unix::fs::PermissionsExt;
    let _turn = ai_log::test_turn();
    let folder = tempfile::tempdir().unwrap();
    let tool = folder.path().join("agent");
    std::fs::write(&tool, "#!/bin/sh\ncat >/dev/null\nprintf '\\033[31mreading é\\033[0m\\nno newline' >&2\necho 'the answer'\n").unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cfg = ai::AiConfig { agent_command: tool.to_string_lossy().into(), allow_agent_reviews: true, ..config("", AiProvider::CustomAgent, "") };
    ai::call_ai(&cfg, "log: agent", None).unwrap();
    ai::call_review_ai(&cfg, "log: agent review", ".").unwrap();
    for prompt in ["log: agent", "log: agent review"] {
        let log = entry(prompt);
        assert_eq!((log.thinking.as_str(), log.reply.as_str(), log.service.as_str()), ("reading é\nno newline", "the answer", "Custom CLI"));
    }
}

#[test]
fn the_log_stays_small() {
    let _turn = ai_log::test_turn();
    let long = "é".repeat(100_000);
    ai_log::record("s".into(), "log: long", || {
        for _ in 0..20 {
            ai_log::add_thinking(ai_log::current(), &long[..20_000]);
        }
        Ok(format!("{long}END"))
    })
    .unwrap();
    let log = entry("log: long");
    assert!(log.thinking.len() < 70_000 && log.reply.len() < 70_000 && log.reply.ends_with("END"));
    assert!(log.reply.starts_with("… [the beginning is not kept]"));
    for _ in 0..60 {
        ai_log::record("s".into(), "log: many", || Ok("ok".into())).unwrap();
    }
    assert!(ai_log::count() <= 50);
    assert!(ai_log::current().is_none());
}

/// Streams the first text at once and the rest when told to.
fn slow_server(first: &'static str, rest: &'static str) -> (String, mpsc::Sender<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (go, wait) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0; 65536];
        let _ = std::io::Read::read(&mut stream, &mut buffer);
        write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{first}").unwrap();
        let _ = wait.recv();
        let _ = stream.write_all(rest.as_bytes());
    });
    (url, go)
}

fn enabled(cx: &mut TestAppContext, root: &str) -> Win {
    let win = open(cx, &[root]);
    with(win, cx, |app| {
        app.session.preferences.ai.enabled = true;
        app.session.preferences.terminal_height = 500.;
        // Requests of tests that run at the same time stay out of sight.
        app.ai_log_search = "log:".into();
    });
    win
}

#[test]
fn the_panel_follows_a_request_while_it_runs() {
    let _turn = ai_log::test_turn();
    ai_log::clear();
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = enabled(cx, &repo.root);
    click(win, cx, "status-ai-log");
    with(win, cx, |app| assert!(app.ai_log_open() && app.terminals.is_empty(), "no shell is started"));

    let (url, go) = slow_server(
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"First thought\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"Finished\"}}]}\n\ndata: [DONE]\n\n",
    );
    let cfg = config(&url, AiProvider::OpenAiCompatible, "m");
    let worker = std::thread::spawn(move || ai::call_ai(&cfg, "log: live", None));
    wait("the thinking arrives before the reply", || {
        ai_log::entries().iter().any(|entry| entry.prompt == "log: live" && entry.thinking == "First thought")
    });
    let id = entry("log: live").id;
    assert!(with(win, cx, |app| app.poll_terminal()), "new thinking redraws the panel");
    with(win, cx, |_| {});
    assert!(bounds(win, cx, &format!("ai-log-thinking-{id}")).is_some());
    assert!(bounds(win, cx, &format!("ai-log-reply-{id}")).is_none());
    // Clearing leaves a running request alone.
    click(win, cx, "term-clear");
    assert_eq!(entry("log: live").state, State::Running);

    go.send(()).unwrap();
    worker.join().unwrap().unwrap();
    assert!(with(win, cx, |app| app.poll_terminal()));
    assert!(bounds(win, cx, &format!("ai-log-reply-{id}")).is_some());
    click(win, cx, "term-clear");
    assert!(!ai_log::entries().iter().any(|entry| entry.id == id));
}

#[test]
fn the_panel_can_be_searched_folded_copied_and_closed() {
    let _turn = ai_log::test_turn();
    ai_log::clear();
    for (prompt, thinking) in [("log: apples", "about fruit"), ("log: bolts", "about metal")] {
        ai_log::record("s".into(), prompt, || {
            ai_log::add_thinking(ai_log::current(), thinking);
            Ok("reply".into())
        })
        .unwrap();
    }
    let (apples, bolts) = (entry("log: apples").id, entry("log: bolts").id);
    let repo = started();
    let cx = &mut TestAppContext::single();
    let win = enabled(cx, &repo.root);
    with(win, cx, App::open_git_console);
    click(win, cx, "term-ai-log-tab");

    click(win, cx, &format!("ai-log-copy-thinking-{bolts}"));
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "about metal");
    let height = |cx: &mut TestAppContext| {
        let place = |id: String, cx: &mut TestAppContext| bounds(win, cx, &id).unwrap().origin.y;
        place(format!("ai-log-thinking-{bolts}"), cx) - place(format!("ai-log-prompt-{bolts}"), cx)
    };
    let closed = height(cx);
    click(win, cx, &format!("ai-log-prompt-{bolts}"));
    assert!(height(cx) > closed, "the prompt starts closed and opens");
    click(win, cx, &format!("ai-log-prompt-{bolts}"));
    assert_eq!(height(cx), closed);

    with(win, cx, |app| {
        app.ai_log_search.clear();
        app.editing = Some(Field::AiLogSearch);
        (app.cursor, app.selection_anchor) = (0, 0);
    });
    type_text(win, cx, "FRUIT");
    assert!(bounds(win, cx, &format!("ai-log-prompt-{apples}")).is_some());
    assert!(bounds(win, cx, &format!("ai-log-prompt-{bolts}")).is_none());
    click(win, cx, "clear-ai-log-search");
    with(win, cx, |app| assert!(std::mem::replace(&mut app.ai_log_search, "log:".into()).is_empty()));
    assert!(bounds(win, cx, &format!("ai-log-prompt-{bolts}")).is_some());

    // Notices stay in their corner, whether the panel is open or not.
    let toast = with(win, cx, |app| {
        app.toasts.clear();
        app.push_toast(ToastVariant::Loading, "Working", "", 0)
    });
    let id = format!("notice-toast-{toast}");
    let open = bounds(win, cx, &id).unwrap();
    with(win, cx, |app| app.terminal_open = false);
    assert_eq!(bounds(win, cx, &id).unwrap(), open);
    with(win, cx, |app| {
        app.toasts.clear();
        app.terminal_open = true;
    });

    // AI work also happens away from the graph, where the terminal has never been shown.
    with(win, cx, |app| app.settings = true);
    assert!(bounds(win, cx, "ai-log-screen").is_some() && bounds(win, cx, "term-git-console-tab").is_none());
    with(win, cx, App::open_git_console);
    assert!(bounds(win, cx, "git-console-screen").is_none());
    with(win, cx, |app| app.settings = false);
    assert!(bounds(win, cx, "git-console-screen").is_some());

    click(win, cx, "status-ai-log");
    click(win, cx, "status-ai-log");
    assert!(!with(win, cx, |app| app.terminal_open), "the same icon closes it");
    with(win, cx, App::open_ai_log);
    with(win, cx, |app| app.editing = None);
    keys(win, cx, "escape");
    with(win, cx, |app| {
        assert!(!app.terminal_open);
        app.session.preferences.ai.enabled = false;
        app.open_git_console();
    });
    assert!(bounds(win, cx, "status-ai-log").is_none() && bounds(win, cx, "term-ai-log-tab").is_none());
}
