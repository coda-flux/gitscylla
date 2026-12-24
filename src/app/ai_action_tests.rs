//! Drives the AI actions against a local stand-in server, so no text leaves the machine.

use super::state_tests::{finish_task, refresh, Fixture};
use crate::test_server::TestServer;
use crate::*;
use git::ops_tests::commit_file;
use gpui::TestAppContext;

type Ui = gpui::Entity<App>;

const CHAT: &str = "/v1/chat/completions";

fn reply(server: &TestServer, text: &str) {
    server.route(CHAT, 200, &serde_json::json!({"choices": [{"message": {"content": text}}]}).to_string());
}

fn open(repo: &Fixture, server: &TestServer, cx: &mut TestAppContext) -> Ui {
    let app = repo.open(cx);
    app.update(cx, |app, _| {
        let cfg = &mut app.session.preferences.ai;
        cfg.enabled = true;
        cfg.endpoint = format!("{}/v1", server.url);
        cfg.model = "test-model".into();
        cfg.api_key = "test-key".into();
        cfg.timeout_secs = 10;
    });
    app
}

/// Lets a running AI request finish and its result reach the app.
fn finish_ai(app: &Ui, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    cx.run_until_parked();
    while app.read_with(cx, |app, _| app.ai_busy) {
        assert!(std::time::Instant::now() < deadline, "AI work did not finish");
        std::thread::sleep(Duration::from_millis(5));
        cx.background_executor.advance_clock(Duration::from_millis(60));
        cx.run_until_parked();
    }
    finish_task(app, cx);
}

fn ai(app: &Ui, cx: &mut TestAppContext, action: impl FnOnce(&mut App, &mut Context<App>)) {
    app.update(cx, action);
    finish_ai(app, cx);
}

fn assert_ok(app: &Ui, cx: &mut TestAppContext) {
    app.read_with(cx, |app, _| {
        assert!(!app.error, "{}", app.notice);
        assert!(app.ai_generation_toast.is_none());
        assert!(!app.toasts.iter().any(|toast| toast.variant == ToastVariant::Loading));
    });
}

fn assert_refused(app: &Ui, cx: &mut TestAppContext, reason: &str) {
    app.read_with(cx, |app, _| {
        assert!(app.error, "expected a refusal, got: {}", app.notice);
        assert!(app.notice.contains(reason), "{}", app.notice);
        assert!(!app.ai_busy && app.ai_generation_toast.is_none());
    });
}

fn log(repo: &Fixture) -> Vec<String> {
    repo.git(&["log", "--format=%s"]).lines().map(str::to_string).collect()
}

/// Two staged files, an extra unstaged edit in one of them, and a plan with one commit for each.
fn composed(server: &TestServer, cx: &mut TestAppContext) -> (Fixture, Ui) {
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "a\n", "one");
    commit_file(&repo.root, "b.txt", "b\n", "two");
    repo.write("a.txt", "a staged\n");
    repo.write("b.txt", "b staged\n");
    repo.git(&["add", "."]);
    repo.write("b.txt", "b staged\nb unstaged\n");
    reply(
        server,
        r#"Here is the plan: {"commits":[{"summary":"Change a","body":"Why a","hunks":["H1"]},{"summary":"Change b","hunks":["H2"]}]}"#,
    );
    let app = open(&repo, server, cx);
    ai(&app, cx, |app, cx| app.compose_commits_ai(cx));
    assert_ok(&app, cx);
    app.read_with(cx, |app, _| {
        let plan = app.ai_compose.as_ref().unwrap();
        assert!(plan.can_apply && plan.commits.len() == 2 && plan.ungrouped_files.is_empty());
    });
    assert_eq!(log(&repo), ["two", "one"], "a plan alone changes nothing");
    (repo, app)
}

#[test]
fn ai_actions_send_nothing_while_ai_is_off() {
    let server = TestServer::with_routes(&[]);
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.write("a.txt", "two\n");
    repo.git(&["stash"]);
    repo.write("a.txt", "three\n");
    repo.git(&["add", "."]);
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    app.update(cx, |app, cx| {
        app.session.preferences.ai.enabled = false;
        app.select_commit(0);
        let actions: [fn(&mut App, &mut Context<App>); 8] = [
            App::generate_commit_message_ai,
            App::generate_stash_message_ai,
            App::explain_commit_ai,
            App::explain_stash_ai,
            App::compose_commits_ai,
            App::recompose_commit_ai,
            |app, cx| app.review_commit_ai(0, cx),
            |app, cx| app.review_staged_ai(None, cx),
        ];
        for (index, action) in actions.into_iter().enumerate() {
            app.settings = false;
            action(app, cx);
            assert!(app.settings && app.prefs_section == "AI", "action {index} should open the AI settings");
            assert!(!app.ai_busy && !app.error);
        }
    });
    assert!(server.requests().is_empty());
}

#[test]
fn commit_message_uses_the_staged_changes_only() {
    let server = TestServer::with_routes(&[]);
    reply(&server, "<summary>Add greeting</summary>\n<body>Says hello.</body>");
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "Earlier work");
    repo.write("a.txt", "staged text\n");
    repo.git(&["add", "."]);
    repo.write("a.txt", "private unstaged text\n");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    app.update(cx, |app, _| app.session.preferences.ai.commit_instructions = "Write like a pirate".into());
    ai(&app, cx, |app, cx| {
        app.generate_commit_message_ai(cx);
        assert!(app.ai_busy && app.ai_generation_toast.is_some());
        app.generate_commit_message_ai(cx);
    });
    assert_ok(&app, cx);
    app.read_with(cx, |app, _| {
        assert_eq!((app.summary.as_str(), app.description.as_str()), ("Add greeting", "Says hello."));
    });
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "a second click must not send a second request");
    assert!(requests[0].contains("staged text") && !requests[0].contains("private unstaged"));
    assert!(requests[0].contains("Earlier work") && requests[0].contains("Write like a pirate"));
    assert_eq!(log(&repo), ["Earlier work"], "nothing is committed");

    repo.git(&["reset"]);
    ai(&app, cx, |app, cx| app.generate_commit_message_ai(cx));
    assert!(server.requests()[1].contains("private unstaged"), "without staged changes it uses the rest");

    repo.git(&["checkout", "--", "."]);
    ai(&app, cx, |app, cx| app.generate_commit_message_ai(cx));
    assert_refused(&app, cx, "No staged or unstaged diff");
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn failed_or_outdated_replies_keep_the_draft() {
    let server = TestServer::with_routes(&[]);
    server.route(CHAT, 500, "overloaded");
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.write("a.txt", "two\n");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    ai(&app, cx, |app, cx| {
        app.summary = "My draft".into();
        app.generate_commit_message_ai(cx);
    });
    assert_refused(&app, cx, "500");
    app.read_with(cx, |app, _| {
        assert_eq!(app.summary, "My draft");
        assert!(app.toasts.iter().any(|toast| toast.variant == ToastVariant::Error));
    });

    // The user opens another repository while the request is running.
    reply(&server, "<summary>For the first repository</summary>");
    let other = Fixture::new();
    commit_file(&other.root, "b.txt", "one\n", "other");
    app.update(cx, |app, cx| {
        app.generate_commit_message_ai(cx);
        app.open(other.root.clone());
    });
    finish_task(&app, cx);
    app.read_with(cx, |app, _| assert!(app.repo.root == other.root && app.ai_busy));
    finish_ai(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(app.summary.is_empty(), "{}", app.summary);
        assert!(app.ai_generation_toast.is_none());
    });
}

#[test]
fn stash_messages_and_explanations_show_their_result() {
    let server = TestServer::with_routes(&[]);
    let repo = Fixture::new();
    let first = commit_file(&repo.root, "a.txt", "first text\n", "one");
    repo.git(&["commit", "--allow-empty", "-m", "Empty"]);
    repo.write("a.txt", "work in progress\n");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    reply(&server, "<summary>Half a feature</summary>");
    ai(&app, cx, |app, cx| app.generate_stash_message_ai(cx));
    assert_ok(&app, cx);
    app.read_with(cx, |app, _| assert_eq!(app.stash_message, "Half a feature"));
    assert!(server.requests()[0].contains("work in progress"));

    repo.git(&["stash", "push", "-m", "Parked"]);
    refresh(&app, cx);
    ai(&app, cx, |app, cx| app.generate_stash_message_ai(cx));
    assert_refused(&app, cx, "No working-tree diff");

    let select = |app: &mut App, id: &str| {
        let index = app.repo.commits.iter().position(|commit| commit.id == id).unwrap();
        app.select_commit(index);
    };
    let empty = repo.git(&["rev-parse", "HEAD"]);
    ai(&app, cx, |app, cx| {
        select(app, &empty);
        app.explain_commit_ai(cx);
    });
    assert_refused(&app, cx, "no diff to explain");

    reply(&server, "<summary>Adds a file</summary><body>With one line.</body>");
    ai(&app, cx, |app, cx| {
        select(app, &first);
        app.explain_commit_ai(cx);
    });
    assert_ok(&app, cx);
    app.read_with(cx, |app, _| {
        let tab = app.ai_result_tab.as_ref().unwrap();
        assert_eq!(tab.title, format!("Commit explanation · {}", &first[..7]));
        assert_eq!(tab.text, "Adds a file\n\nWith one line.");
        assert_eq!(app.tab, DocTab::AiResult.key());
    });
    assert!(server.requests().last().unwrap().contains("first text"));

    ai(&app, cx, |app, cx| {
        app.select_stash("stash@{0}");
        app.explain_commit_ai(cx);
    });
    assert_ok(&app, cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.ai_result_tab.as_ref().unwrap().title, "Stash explanation · stash@{0}");
    });
    assert!(server.requests().last().unwrap().contains("work in progress"));
}

#[test]
fn composed_commits_take_only_staged_changes() {
    let server = TestServer::with_routes(&[]);
    let cx = &mut TestAppContext::single();
    let (repo, app) = composed(&server, cx);
    assert!(!server.requests()[0].contains("b unstaged"));
    app.update(cx, |app, _| app.apply_ai_compose());
    finish_task(&app, cx);
    assert_ok(&app, cx);
    assert_eq!(log(&repo), ["Change b", "Change a", "two", "one"]);
    assert_eq!(repo.git(&["show", "-s", "--format=%b", "HEAD~1"]), "Why a");
    assert_eq!(repo.git(&["show", "--name-only", "--format=", "HEAD~1"]), "a.txt");
    assert_eq!(repo.git(&["show", "HEAD:b.txt"]), "b staged");
    assert_eq!(repo.read("b.txt"), "b staged\nb unstaged\n");
    app.read_with(cx, |app, _| assert!(app.ai_compose.is_none()));
}

/// Everything a split changes, and everything it must not change.
fn split_state(repo: &Fixture) -> [String; 5] {
    [
        repo.git(&["rev-parse", "HEAD"]),
        repo.git(&["branch", "--show-current"]),
        repo.git(&["write-tree"]),
        repo.git(&["status", "--porcelain"]),
        repo.read("a.txt") + &repo.read("b.txt"),
    ]
}

fn step(app: &Ui, cx: &mut TestAppContext, redo: bool) {
    app.update(cx, |app, _| app.move_history(redo));
    finish_task(app, cx);
}

#[test]
fn undoing_a_split_brings_back_exactly_what_was_staged() {
    let server = TestServer::with_routes(&[]);
    let cx = &mut TestAppContext::single();
    let (repo, app) = composed(&server, cx);
    let before = split_state(&repo);
    app.update(cx, |app, _| app.apply_ai_compose());
    finish_task(&app, cx);
    let after = split_state(&repo);
    app.read_with(cx, |app, _| assert_eq!(app.undo_stack.last().unwrap().label, "AI commit split"));
    for _ in 0..2 {
        step(&app, cx, false);
        assert_ok(&app, cx);
        assert_eq!(split_state(&repo), before);
        step(&app, cx, true);
        assert_ok(&app, cx);
        assert_eq!(split_state(&repo), after);
    }
    // New staged work is kept, and undo still works once it is unstaged.
    repo.git(&["add", "b.txt"]);
    step(&app, cx, false);
    assert_refused(&app, cx, "Commit or unstage");
    assert_eq!(repo.git(&["show", ":b.txt"]), "b staged\nb unstaged");
    repo.git(&["reset"]);
    step(&app, cx, false);
    assert_eq!(split_state(&repo), before);
}

#[test]
fn splits_made_one_at_a_time_are_undone_one_at_a_time() {
    let server = TestServer::with_routes(&[]);
    let cx = &mut TestAppContext::single();
    let (repo, app) = composed(&server, cx);
    let mut states = vec![split_state(&repo)];
    for index in [1, 0] {
        app.update(cx, |app, _| app.apply_ai_compose_single(index));
        finish_task(&app, cx);
        assert_ok(&app, cx);
        states.push(split_state(&repo));
    }
    for (redo, expected) in [(false, 1), (false, 0), (true, 1), (true, 2)] {
        step(&app, cx, redo);
        assert_ok(&app, cx);
        assert_eq!(split_state(&repo), states[expected]);
    }
}

#[cfg(unix)]
#[test]
fn a_split_that_stops_halfway_can_be_undone() {
    use std::os::unix::fs::PermissionsExt;
    let server = TestServer::with_routes(&[]);
    let cx = &mut TestAppContext::single();
    let (repo, app) = composed(&server, cx);
    let before = split_state(&repo);
    let hook = repo.dir.path().join(".git/hooks/commit-msg");
    repo.write(".git/hooks/commit-msg", "#!/bin/sh\n! grep -q 'Change b' \"$1\"\n");
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    app.update(cx, |app, _| app.apply_ai_compose());
    finish_task(&app, cx);
    assert_eq!(log(&repo), ["Change a", "two", "one"]);
    step(&app, cx, false);
    assert_ok(&app, cx);
    assert_eq!(split_state(&repo), before);
}

#[test]
fn an_outdated_plan_is_never_applied() {
    type Change = fn(&Fixture, &mut App);
    let changes: [(&str, Change); 3] = [
        ("HEAD changed", |repo, _| {
            repo.git(&["commit", "--allow-empty", "--only", "-m", "Elsewhere"]);
        }),
        ("Staged changes were modified", |repo, _| {
            repo.git(&["add", "b.txt"]);
        }),
        ("Repository changed", |_, app| {
            app.ai_compose.as_mut().unwrap().repo_root = "/another/repository".into();
        }),
    ];
    let server = TestServer::with_routes(&[]);
    for (reason, change) in changes {
        for single in [false, true] {
            let cx = &mut TestAppContext::single();
            let (repo, app) = composed(&server, cx);
            let state = || [repo.git(&["rev-parse", "HEAD"]), repo.git(&["write-tree"]), repo.read("b.txt")];
            let before = app.update(cx, |app, _| {
                change(&repo, app);
                let before = state();
                if single {
                    app.apply_ai_compose_single(0);
                } else {
                    app.apply_ai_compose();
                }
                assert!(app.task.is_none());
                before
            });
            assert_refused(&app, cx, reason);
            assert_eq!(state(), before, "{reason}");
        }
    }
}

#[cfg(unix)]
#[test]
fn composed_commits_can_be_made_one_at_a_time() {
    use std::os::unix::fs::PermissionsExt;
    let server = TestServer::with_routes(&[]);
    let cx = &mut TestAppContext::single();
    let (repo, app) = composed(&server, cx);
    let staged = repo.git(&["write-tree"]);

    // A rejected commit keeps the plan and everything that was staged.
    let hook = repo.dir.path().join(".git/hooks/pre-commit");
    repo.write(".git/hooks/pre-commit", "#!/bin/sh\necho lint failed >&2\nexit 1\n");
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    app.update(cx, |app, _| app.apply_ai_compose_single(1));
    assert_refused(&app, cx, "lint failed");
    app.read_with(cx, |app, _| assert_eq!(app.ai_compose.as_ref().unwrap().commits.len(), 2));
    assert_eq!(repo.git(&["write-tree"]), staged);
    assert_eq!(log(&repo), ["two", "one"]);
    std::fs::remove_file(hook).unwrap();

    // The second commit goes first. The other one stays staged and planned.
    app.update(cx, |app, _| app.apply_ai_compose_single(1));
    finish_task(&app, cx);
    assert_ok(&app, cx);
    assert_eq!(log(&repo), ["Change b", "two", "one"]);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "a.txt");
    app.update(cx, |app, _| {
        assert_eq!(app.ai_compose.as_ref().unwrap().commits[0].summary, "Change a");
        app.apply_ai_compose_single(9);
        assert!(app.ai_compose.is_some(), "an unknown commit is ignored");
        app.apply_ai_compose_single(0);
    });
    finish_task(&app, cx);
    assert_ok(&app, cx);
    app.read_with(cx, |app, _| assert!(app.ai_compose.is_none()));
    assert_eq!(log(&repo), ["Change a", "Change b", "two", "one"]);
    assert_eq!(repo.git(&["rev-parse", "HEAD^{tree}"]), staged);
    assert_eq!(repo.read("b.txt"), "b staged\nb unstaged\n");
}

#[test]
fn compose_refuses_unsafe_states_and_bad_plans() {
    let server = TestServer::with_routes(&[]);
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.git(&["switch", "-c", "topic"]);
    commit_file(&repo.root, "a.txt", "theirs\n", "theirs");
    repo.git(&["switch", "main"]);
    repo.write("a.txt", "unstaged\n");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    ai(&app, cx, |app, cx| app.compose_commits_ai(cx));
    assert_refused(&app, cx, "Stage changes first");
    assert!(server.requests().is_empty());

    repo.git(&["add", "."]);
    refresh(&app, cx);
    for (answer, reason) in [("Sorry, no.", "valid commit plan"), (r#"{"commits":[{"summary":"x","hunks":["H9"]}]}"#, "no valid commit groups")] {
        reply(&server, answer);
        ai(&app, cx, |app, cx| app.compose_commits_ai(cx));
        assert_refused(&app, cx, reason);
        app.read_with(cx, |app, _| assert!(app.ai_compose.is_none()));
    }

    repo.git(&["commit", "-m", "ours"]);
    assert!(git::run(&repo.root, &["merge", "topic"]).is_err());
    refresh(&app, cx);
    let sent = server.requests().len();
    ai(&app, cx, |app, cx| app.compose_commits_ai(cx));
    assert_refused(&app, cx, "Resolve merge conflicts");
    ai(&app, cx, |app, cx| {
        app.select_commit(0);
        app.recompose_commit_ai(cx);
    });
    assert_refused(&app, cx, "Finish or abort the in-progress merge");
    assert_eq!(server.requests().len(), sent);
}

#[test]
fn recompose_splits_only_a_clean_head() {
    let server = TestServer::with_routes(&[]);
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "a\n", "one");
    for (file, text) in [("a.txt", "a2\n"), ("b.txt", "b\n"), ("c.txt", "c\n")] {
        repo.write(file, text);
    }
    repo.git(&["add", "."]);
    repo.git(&["commit", "-m", "Big"]);
    let big = repo.git(&["rev-parse", "HEAD"]);
    // The AI forgets c.txt.
    reply(&server, r#"[{"summary":"First","files":["a.txt"]},{"summary":"Second","files":["b.txt"]}]"#);
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    let recompose = |app: &Ui, cx: &mut TestAppContext, subject: &str| {
        refresh(app, cx);
        ai(app, cx, |app, cx| {
            let index = app.repo.commits.iter().position(|commit| commit.subject == subject).unwrap();
            app.select_commit(index);
            app.recompose_commit_ai(cx);
        });
        assert_ok(app, cx);
    };

    repo.write("a.txt", "local edit\n");
    for (subject, why) in [("Big", "Commit or stash"), ("one", "only available for HEAD")] {
        recompose(&app, cx, subject);
        app.update(cx, |app, _| {
            let plan = app.ai_compose.as_ref().unwrap();
            assert!(!plan.can_apply && plan.subtitle.contains(why), "{}", plan.subtitle);
            app.apply_ai_compose();
            assert!(app.task.is_none());
        });
        assert_eq!(repo.git(&["rev-parse", "HEAD"]), big);
        assert_eq!(repo.read("a.txt"), "local edit\n");
    }

    repo.git(&["checkout", "--", "."]);
    recompose(&app, cx, "Big");
    app.update(cx, |app, _| {
        let plan = app.ai_compose.as_ref().unwrap();
        assert!(plan.can_apply && plan.recompose_head);
        assert_eq!(plan.ungrouped_files, ["H3 (c.txt)"], "forgotten changes are pointed out");
        app.apply_ai_compose_single(0);
        assert!(app.ai_compose.is_some(), "a commit can only be split as a whole");
        app.apply_ai_compose();
    });
    finish_task(&app, cx);
    assert_ok(&app, cx);
    assert_eq!(log(&repo), ["Second", "First", "one"]);
    assert_eq!(repo.read("c.txt"), "c\n", "forgotten changes stay in the working tree");
    assert_eq!(repo.git(&["status", "--porcelain"]), "?? c.txt");

    step(&app, cx, false);
    assert_ok(&app, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), big, "the original commit is back");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    step(&app, cx, true);
    assert_eq!(log(&repo), ["Second", "First", "one"]);
    assert_eq!(repo.git(&["status", "--porcelain"]), "?? c.txt");
}

#[test]
fn model_list_and_connection_test_report_back() {
    let server = TestServer::with_routes(&[("/v1/models", r#"{"data":[{"id":"alpha"},{"id":"beta"}]}"#)]);
    reply(&server, "OK");
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    ai(&app, cx, |app, cx| {
        app.session.preferences.ai.model.clear();
        app.fetch_ai_models(cx);
        app.fetch_ai_models(cx);
        assert!(app.ai_fetching_models);
    });
    assert_eq!(server.hits("/v1/models"), 1);
    app.read_with(cx, |app, _| {
        assert!(!app.ai_fetching_models && !app.error, "{}", app.notice);
        assert_eq!(app.ai_fetched_models, ["alpha", "beta"]);
        assert_eq!(app.session.preferences.ai.model, "alpha", "an empty choice takes the first model");
    });
    ai(&app, cx, |app, cx| {
        app.session.preferences.ai.model = "beta".into();
        app.fetch_ai_models(cx);
    });
    app.read_with(cx, |app, _| assert_eq!(app.session.preferences.ai.model, "beta"));
    ai(&app, cx, |app, cx| app.test_ai_connection(cx));
    app.read_with(cx, |app, _| assert!(!app.error && app.notice.contains("connected (OK)"), "{}", app.notice));

    server.route(CHAT, 401, "");
    server.route("/v1/models", 401, "");
    ai(&app, cx, |app, cx| app.test_ai_connection(cx));
    assert_refused(&app, cx, "401");
    ai(&app, cx, |app, cx| app.fetch_ai_models(cx));
    app.read_with(cx, |app, _| {
        assert!(app.error && !app.ai_fetching_models);
        assert!(!app.notice.contains("test-key"));
        assert_eq!(app.ai_fetched_models.len(), 2, "a failure keeps the last list");
    });
}

#[test]
fn reviews_send_the_chosen_changes() {
    let server = TestServer::with_routes(&[]);
    reply(&server, "Looks good.");
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "committed text\n", "one");
    repo.write("a.txt", "staged a\n");
    repo.write("b.txt", "staged b\n");
    repo.git(&["add", "."]);
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    ai(&app, cx, |app, cx| app.review_commit_ai(0, cx));
    assert_ok(&app, cx);
    app.read_with(cx, |app, _| {
        let tab = app.ai_result_tab.as_ref().unwrap();
        assert!(tab.title == "Commit review" && tab.text.ends_with("Looks good."), "{}", tab.text);
    });
    ai(&app, cx, |app, cx| app.review_staged_ai(Some("b.txt".into()), cx));
    ai(&app, cx, |app, cx| app.review_staged_ai(None, cx));
    assert_ok(&app, cx);
    let requests = server.requests();
    assert!(requests[0].contains("committed text") && !requests[0].contains("staged a"));
    assert!(requests[1].contains("staged b") && !requests[1].contains("staged a"));
    assert!(requests[2].contains("staged b") && requests[2].contains("staged a"));

    repo.git(&["reset", "--hard"]);
    ai(&app, cx, |app, cx| app.review_staged_ai(None, cx));
    assert_refused(&app, cx, "no changes to review");

    // Coding agents can run tools, so reviews need separate permission.
    repo.write("a.txt", "again\n");
    repo.git(&["add", "."]);
    ai(&app, cx, |app, cx| {
        app.session.preferences.ai.provider = ai::AiProvider::CustomAgent;
        app.session.preferences.ai.agent_command = "/nonexistent/agent".into();
        app.review_staged_ai(None, cx);
    });
    assert_refused(&app, cx, "Allow coding agents for AI reviews");
    assert_eq!(server.requests().len(), 3);
}

#[test]
fn merge_requests_are_explained_and_reviewed_without_posting() {
    let mr = r#"{"iid":5,"project_id":7,"title":"Add search","state":"opened"}"#;
    let base = "/api/v4/projects/7/merge_requests/5";
    let changes = format!("{base}/changes");
    let server = TestServer::with_routes(&[
        ("/api/v4/projects/7", r#"{"id":7,"name":"app","path_with_namespace":"group/app"}"#),
        (base, mr),
        (&changes, r#"{"changes":[{"old_path":"a.txt","new_path":"a.txt","diff":"@@ -1 +1 @@\n-a\n+found it\n"}]}"#),
        (&format!("{base}/commits"), r#"[{"message":"Index the words"}]"#),
    ]);
    reply(&server, "It adds search.");
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    app.update(cx, |app, _| {
        app.poll();
        app.session.preferences.gitlab.server_url = server.url.clone();
        app.open_gitlab_mr_in_project(7, serde_json::from_str(mr).unwrap());
    });
    ai(&app, cx, |app, cx| app.explain_gitlab_mr_ai(cx));
    assert_refused(&app, cx, "No GitLab token");
    assert!(server.requests().is_empty());

    gitlab::save_token_keychain(&server.url, "gitlab-token").unwrap();
    ai(&app, cx, |app, cx| app.explain_gitlab_mr_ai(cx));
    assert_ok(&app, cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.ai_result_tab.as_ref().unwrap().text, "# Add search\n\nIt adds search.");
    });
    ai(&app, cx, |app, cx| app.review_gitlab_mr_ai(cx));
    assert_ok(&app, cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.ai_result_tab.as_ref().unwrap().title, "Merge Request Review (Local)");
    });
    let (to_ai, to_gitlab): (Vec<_>, Vec<_>) = server.requests().into_iter().partition(|request| request.contains(CHAT));
    assert_eq!(to_ai.len(), 2);
    assert!(to_ai[0].contains("Index the words"));
    for request in to_ai {
        assert!(request.contains("found it") && !request.contains("gitlab-token"));
    }
    for request in to_gitlab {
        assert!(request.starts_with("GET ") && !request.contains("test-key"), "{request}");
    }

    let sent = server.requests().len();
    app.update(cx, |app, cx| {
        app.session.preferences.ai.provider = ai::AiProvider::CustomAgent;
        app.explain_gitlab_mr_ai(cx);
        assert!(app.settings && !app.ai_busy, "agents are not used for merge requests");
    });
    assert_eq!(server.requests().len(), sent);
}
