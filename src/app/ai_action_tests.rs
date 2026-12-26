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
        assert_eq!(tab.text, "# Adds a file\n\nWith one line.");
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
    app.read_with(cx, |app, _| assert!(app.task.is_some(), "hooks must not freeze the window"));
    finish_task(&app, cx);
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
    assert_eq!(server.hits("/v1/models"), 1, "nothing changed, so the second click has nothing to add");
    app.read_with(cx, |app, _| {
        assert!(!app.ai_fetching_models && !app.error, "{}", app.notice);
        assert_eq!(app.ai_fetched_models, ["alpha", "beta"]);
        assert_eq!(app.session.preferences.ai.model, "", "the user chooses which model to pay for");
        assert!(app.notice.ends_with("Choose one to use"), "{}", app.notice);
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
        assert!(tab.title == "Commit review" && tab.text.starts_with("# Commit ") && tab.text.contains(" (one)\n\n") && tab.text.ends_with("Looks good."), "{}", tab.text);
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
        app.open_gitlab_mr_in_project(git_host::ProjectRef { id: 7, path: "group/app".into() }, serde_json::from_str(mr).unwrap());
    });
    ai(&app, cx, |app, cx| app.explain_gitlab_mr_ai(cx));
    assert_refused(&app, cx, "Connect your GitLab account");
    assert!(server.requests().is_empty());

    gitlab::save_token_keychain(GitHost::GitLab, &server.url, "gitlab-token").unwrap();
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
    // Someone pushes while the tab is open. The AI sees that, and then the tab shows it too.
    let shown = |cx: &mut TestAppContext| {
        app.update(cx, |app, _| {
            app.poll();
            let viewer = app.gitlab_mr_viewer.as_ref().unwrap();
            assert!(viewer.ai_rx.is_none());
            (viewer.mr.title.clone(), viewer.changes.as_ref().unwrap()[0].diff.contains("found it faster"), viewer.error.is_some() || viewer.changes_error.is_some())
        })
    };
    app.update(cx, |app, _| app.gitlab_mr_viewer.as_mut().unwrap().error = None);
    assert_eq!(shown(cx), ("Add search".into(), false, false));
    server.route(base, 200, &mr.replace("Add search", "Add faster search"));
    server.route(&changes, 200, r#"{"changes":[{"old_path":"a.txt","new_path":"a.txt","diff":"@@ -1 +1 @@\n-a\n+found it faster\n"}]}"#);
    ai(&app, cx, |app, cx| app.review_gitlab_mr_ai(cx));
    assert_ok(&app, cx);
    let review = server.requests().into_iter().rfind(|request| request.contains(CHAT)).unwrap();
    assert!(review.contains("found it faster") && review.contains("Add faster search"), "{review}");
    assert_eq!(shown(cx), ("Add faster search".into(), true, false));
    server.route(&changes, 500, "");
    ai(&app, cx, |app, cx| app.review_gitlab_mr_ai(cx));
    app.read_with(cx, |app, _| assert!(app.error, "it does not review the old version"));
    assert_eq!(shown(cx), ("Add faster search".into(), true, false), "the AI request says what went wrong");
    let (to_ai, to_gitlab): (Vec<_>, Vec<_>) = server.requests().into_iter().partition(|request| request.contains(CHAT));
    assert_eq!(to_ai.len(), 3);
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

#[test]
fn pull_requests_are_explained_and_reviewed_without_posting() {
    let base = "/api/v3/repos/team/app";
    let server = TestServer::with_routes(&[
        (base, r#"{"id":7,"name":"app","full_name":"team/app"}"#),
        ("/api/graphql", r#"{"data":{"repository":{"pullRequest":{"number":5,"title":"Add search","state":"OPEN","url":"https://github.test/5","headRefName":"search","baseRefName":"main","repository":{"databaseId":7,"nameWithOwner":"team/app"}}}}}"#),
        (&format!("{base}/pulls/5/files"), r#"[{"filename":"a.txt","status":"modified","patch":"@@ -1 +1 @@\n-a\n+found it"}]"#),
        (&format!("{base}/pulls/5/commits"), r#"[{"sha":"a","commit":{"message":"Index the words"}}]"#),
    ]);
    reply(&server, "It adds search.");
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    app.update(cx, |app, _| {
        app.poll();
        app.session.preferences.github.server_url = server.url.clone();
        gitlab::save_token_keychain(GitHost::GitHub, &server.url, "github-token").unwrap();
        let mut pr: gitlab::GitLabMergeRequest =
            serde_json::from_str(r#"{"iid":5,"project_id":7,"title":"Add search","state":"opened"}"#).unwrap();
        pr.host = GitHost::GitHub;
        app.open_gitlab_mr_in_project(git_host::ProjectRef { id: 7, path: "team/app".into() }, pr);
    });
    for (action, title) in [
        (App::explain_gitlab_mr_ai as fn(&mut App, &mut Context<App>), "Pull request explanation · #5"),
        (App::review_gitlab_mr_ai, "Pull Request Review (Local)"),
    ] {
        ai(&app, cx, action);
        assert_ok(&app, cx);
        app.read_with(cx, |app, _| assert_eq!(app.ai_result_tab.as_ref().unwrap().title, title));
    }
    let (to_ai, to_github): (Vec<_>, Vec<_>) = server.requests().into_iter().partition(|request| request.contains(CHAT));
    assert!(to_ai.len() == 2 && to_ai[0].contains("Index the words") && to_ai[0].contains("GitHub Pull Request #5"));
    for request in to_ai {
        assert!(request.contains("found it") && !request.contains("github-token") && !request.contains("GitLab"), "{request}");
    }
    for request in to_github {
        assert!(request.starts_with("GET ") || request.starts_with("POST /api/graphql "), "{request}");
        assert!(!request.contains("test-key") && !request.contains("mutation"), "{request}");
    }
}

#[test]
fn models_come_from_the_chosen_provider_only() {
    let list = |ids: &[&str]| serde_json::json!({"data": ids.iter().map(|id| serde_json::json!({"id": id})).collect::<Vec<_>>()}).to_string();
    let server = TestServer::with_routes(&[("/v1/models", &list(&["claude-a-20260101", "claude-b"]))]);
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);

    // Each provider has its own key, and the key for one is never sent to another.
    ai(&app, cx, |app, cx| {
        app.session.preferences.ai.select_provider(ai::AiProvider::OpenRouter);
        app.session.preferences.ai.endpoint = format!("{}/v1", server.url);
        app.session.preferences.ai.select_provider(ai::AiProvider::OpenAiCompatible);
        assert_eq!(app.session.preferences.ai.api_key, "test-key");
        app.ai_fetched_models = vec!["old".into()];
        app.editing = Some(Field::AiApiKey);
        app.ai_model_filter = "old".into();
        app.choose_ai_provider(ai::AiProvider::OpenRouter, cx);
        assert!(app.ai_model_filter.is_empty(), "a filter for one provider would hide the models of another");
        assert!(app.ai_fetched_models.is_empty() && app.editing.is_none());
        assert_eq!(app.session.preferences.ai.api_key, "");
    });
    let request = server.requests().pop().unwrap();
    assert!(request.starts_with("GET /v1/models ") && !request.contains("test-key"), "{request}");
    // Neither is a key sent to a new endpoint without a click.
    let sent = server.requests().len();
    ai(&app, cx, |app, cx| {
        app.choose_ai_provider(ai::AiProvider::OpenAiCompatible, cx);
        assert_eq!(app.session.preferences.ai.api_key, "test-key", "it is back with its own provider");
    });
    assert!(server.requests().pop().unwrap().contains("Bearer test-key"));
    assert_eq!(server.requests().len(), sent + 1);
    ai(&app, cx, |app, cx| {
        app.reload_ai_models(false, cx);
        assert!(!app.ai_fetching_models);
    });

    // Clicking the chosen provider again keeps its settings and loads the list.
    ai(&app, cx, |app, cx| {
        app.session.preferences.ai.provider = ai::AiProvider::Anthropic;
        app.session.preferences.ai.model = "claude-a".into();
        app.choose_ai_provider(ai::AiProvider::Anthropic, cx);
        assert!(app.ai_fetching_models);
    });
    let request = server.requests().pop().unwrap();
    assert!(request.starts_with("GET /v1/models?limit=1000 ") && request.contains("x-api-key: test-key"), "{request}");
    app.read_with(cx, |app, _| {
        assert_eq!(app.ai_fetched_models, ["claude-a-20260101", "claude-b"]);
        assert_eq!(app.session.preferences.ai.model, "claude-a");
        assert!(app.notice.ends_with("from Anthropic"), "a short name is fine: {}", app.notice);
    });
    ai(&app, cx, |app, cx| {
        app.session.preferences.ai.model = "claude-retired".into();
        app.reload_ai_models(true, cx);
    });
    app.read_with(cx, |app, _| assert!(app.notice.ends_with("claude-retired is not one of them"), "{}", app.notice));

    // A list that arrives after the settings changed is dropped, and the right one is loaded.
    let other = TestServer::with_routes(&[("/v1/models", &list(&["only"]))]);
    ai(&app, cx, |app, cx| {
        app.reload_ai_models(true, cx);
        app.session.preferences.ai.endpoint = format!("{}/v1", other.url);
        app.session.preferences.ai.model.clear();
        app.reload_ai_models(true, cx);
    });
    ai(&app, cx, |_, _| {});
    app.read_with(cx, |app, _| {
        assert_eq!(app.ai_fetched_models, ["only"]);
        assert_eq!(app.session.preferences.ai.model, "only", "there is nothing to choose");
    });
}

#[test]
fn requests_leave_out_settings_that_models_refuse() {
    let sent = |server: &TestServer| -> Vec<serde_json::Value> {
        server.requests().iter().map(|request| serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap()).collect()
    };
    let config = |server: &TestServer, provider| ai::AiConfig {
        enabled: true,
        provider,
        endpoint: format!("{}/v1", server.url),
        model: "m".into(),
        api_key: "test-key".into(),
        timeout_secs: 10,
        ..Default::default()
    };
    let ok = || (200, serde_json::json!({"choices": [{"message": {"content": "OK"}}]}).to_string());
    let refuse = |text: &str| (400, serde_json::json!({"error": {"message": text}}).to_string());

    let server = TestServer::start(vec![ok()]);
    ai::call_ai(&config(&server, ai::AiProvider::OpenAi), "hi", None).unwrap();
    let request = &sent(&server)[0];
    assert_eq!(request["max_completion_tokens"], 16_384);
    assert!(request.get("max_tokens").is_none() && request.get("temperature").is_none(), "{request}");

    let server = TestServer::start(vec![(200, r#"{"content":[{"text":"OK"}]}"#.into())]);
    ai::call_ai(&config(&server, ai::AiProvider::Anthropic), "hi", None).unwrap();
    let request = &sent(&server)[0];
    assert!(request["max_tokens"] == 16_384 && request.get("temperature").is_none(), "{request}");

    let server = TestServer::start(vec![(200, r#"{"candidates":[{"content":{"parts":[{"text":"OK"}]}}]}"#.into())]);
    ai::call_ai(&config(&server, ai::AiProvider::Google), "hi", None).unwrap();
    assert_eq!(sent(&server)[0]["generationConfig"], serde_json::json!({"maxOutputTokens": 16_384, "thinkingConfig": {"includeThoughts": true}}));

    // Other services keep the usual settings until the model refuses them.
    let server = TestServer::start(vec![refuse("Use 'max_completion_tokens' instead."), refuse("'temperature' is not supported."), ok()]);
    assert_eq!(ai::call_ai(&config(&server, ai::AiProvider::OpenAiCompatible), "hi", None).unwrap(), "OK");
    let requests = sent(&server);
    assert!(requests[0]["max_tokens"] == 16_384 && requests[0]["temperature"] == 0.2, "{}", requests[0]);
    assert!(requests[2]["max_completion_tokens"] == 16_384 && requests[2].get("temperature").is_none() && requests[2].get("max_tokens").is_none(), "{}", requests[2]);

    let server = TestServer::with_routes(&[]);
    server.route(CHAT, 400, "temperature");
    let error = ai::call_ai(&config(&server, ai::AiProvider::OpenRouter), "hi", None).unwrap_err();
    assert!(error.contains("temperature") && server.requests().len() == 2, "it does not try forever: {error}");
    server.route(CHAT, 404, "{}");
    let error = ai::call_ai(&config(&server, ai::AiProvider::OpenRouter), "hi", None).unwrap_err();
    assert!(error.contains("may no longer be available"), "{error}");
}

/// A server that takes requests and never answers. Returns its address, and a signal for each dropped connection.
pub(super) fn silent_server() -> (String, mpsc::Receiver<()>, mpsc::Receiver<()>) {
    use std::io::Read;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let ((asked, asks), (dropped, drops)) = (mpsc::channel(), mpsc::channel());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, asked, dropped) = (stream.unwrap(), asked.clone(), dropped.clone());
            std::thread::spawn(move || {
                let mut buffer = [0; 65536];
                let mut first = true;
                while stream.read(&mut buffer).is_ok_and(|size| size > 0) {
                    if std::mem::take(&mut first) {
                        let _ = asked.send(());
                    }
                }
                let _ = dropped.send(());
            });
        }
    });
    (url, asks, drops)
}

pub(super) const SOON: Duration = Duration::from_secs(8);

#[test]
fn a_running_request_can_be_cancelled() {
    let (url, asks, drops) = silent_server();
    let server = TestServer::with_routes(&[]);
    reply(&server, "<summary>Second</summary>");
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.write("a.txt", "two\n");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    let real = app.read_with(cx, |app, _| app.session.preferences.ai.endpoint.clone());
    let actions: [fn(&mut App, &mut Context<App>); 3] =
        [App::generate_commit_message_ai, App::test_ai_connection, |app, cx| app.review_commit_ai(0, cx)];
    for action in actions {
        app.update(cx, |app, cx| {
            app.session.preferences.ai.endpoint = url.clone();
            app.session.preferences.ai.timeout_secs = 60;
            action(app, cx);
            assert!(app.ai_busy && app.ai_generation_toast.is_some());
        });
        asks.recv_timeout(SOON).expect("the request was sent");
        app.update(cx, |app, _| {
            app.cancel_ai();
            assert!(!app.ai_busy && app.ai_generation_toast.is_none() && !app.error && app.toasts.is_empty());
            assert!(app.notice.contains("Cancelled"));
        });
        drops.recv_timeout(SOON).expect("the connection is closed, not just forgotten");
    }

    // The cancelled request does not disturb the next one.
    ai(&app, cx, |app, cx| {
        app.session.preferences.ai.endpoint = real;
        app.generate_commit_message_ai(cx);
    });
    assert_ok(&app, cx);
    app.update(cx, |app, _| {
        assert_eq!(app.summary, "Second");
        app.notice = "unchanged".into();
        app.cancel_ai();
        assert_eq!(app.notice, "unchanged", "nothing runs, so nothing is cancelled");
    });
}

#[cfg(unix)]
#[test]
fn a_running_coding_agent_can_be_cancelled() {
    use std::os::unix::fs::PermissionsExt;
    let server = TestServer::with_routes(&[]);
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.write("a.txt", "two\n");
    let folder = tempfile::tempdir().unwrap();
    let (tool, pid) = (folder.path().join("agent"), folder.path().join("pid"));
    std::fs::write(&tool, format!("#!/bin/sh\necho $$ > '{0}.new'\nmv '{0}.new' '{0}'\nexec sleep 30\n", pid.display())).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    app.update(cx, |app, cx| {
        let cfg = &mut app.session.preferences.ai;
        cfg.select_provider(ai::AiProvider::CustomAgent);
        cfg.agent_command = tool.to_string_lossy().into();
        app.generate_commit_message_ai(cx);
    });
    let wait = |done: &dyn Fn() -> bool| {
        let end = std::time::Instant::now() + SOON;
        while !done() {
            assert!(std::time::Instant::now() < end, "took too long");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait(&|| pid.exists());
    let id = std::fs::read_to_string(&pid).unwrap();
    let runs = || std::process::Command::new("kill").args(["-0", id.trim()]).output().unwrap().status.success();
    assert!(runs());
    app.update(cx, |app, _| app.cancel_ai());
    wait(&|| !runs());
}

#[test]
fn hidden_progress_comes_back_and_is_not_pushed_out() {
    let (url, ..) = silent_server();
    let server = TestServer::with_routes(&[]);
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.write("a.txt", "two\n");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    app.update(cx, |app, cx| {
        app.session.preferences.ai.endpoint = url;
        app.generate_commit_message_ai(cx);
        for number in 0..5 {
            app.show_toast(ToastVariant::Success, format!("Other {number}"), "", 5000);
        }
        let shown = |app: &App| app.toasts.iter().any(|toast| Some(toast.id) == app.ai_generation_toast);
        assert!(app.toasts.len() == 3 && shown(app));
        app.toasts.clear();
        app.explain_commit_ai(cx);
        assert!(app.toasts.len() == 1 && shown(app));
        assert_eq!(app.toasts[0].title, "Generating commit message…");
        app.cancel_ai();
        assert!(app.toasts.is_empty() && !app.ai_busy);
    });
}

#[test]
fn text_written_while_waiting_is_kept() {
    let server = TestServer::with_routes(&[]);
    reply(&server, "<summary>From AI</summary>\n<body>AI details</body>");
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.write("a.txt", "two\n");
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    let commit = |app: &App| (app.summary.clone(), app.description.clone());
    let from_ai = ("From AI".to_string(), "AI details".to_string());

    // Text from before the click is what the user asked to replace.
    app.update(cx, |app, _| app.summary = "draft".into());
    ai(&app, cx, |app, cx| app.generate_commit_message_ai(cx));
    app.read_with(cx, |app, _| assert!(commit(app) == from_ai && app.ai_suggestion.is_none()));

    ai(&app, cx, |app, cx| {
        app.generate_commit_message_ai(cx);
        app.description = "my reasons".into();
    });
    app.update(cx, |app, _| {
        assert_eq!(app.description, "my reasons");
        assert!(!app.error && !app.ai_busy && app.notice.contains("Your own text was kept"));
        let [toast] = app.toasts.iter().filter(|toast| toast.content == "From AI").collect::<Vec<_>>().try_into().unwrap();
        assert_eq!(toast.id, app.ai_suggestion.as_ref().unwrap().toast_id);
        for _ in 0..5 {
            app.show_toast(ToastVariant::Success, "Other", "", 5000);
        }
        assert!(app.toasts.iter().any(|toast| toast.content == "From AI"), "other messages must not push it out");
        let root = std::mem::replace(&mut app.repo.root, "/another".into());
        app.use_ai_suggestion();
        assert!(app.error && app.description == "my reasons" && app.ai_suggestion.is_some());
        app.repo.root = root;
        app.use_ai_suggestion();
        assert!(commit(app) == from_ai && app.ai_suggestion.is_none());
        assert!(app.toasts.iter().all(|toast| toast.content != "From AI"));
    });

    ai(&app, cx, |app, cx| {
        app.generate_stash_message_ai(cx);
        app.stash_message = "my stash".into();
    });
    app.update(cx, |app, _| {
        assert_eq!(app.stash_message, "my stash");
        app.use_ai_suggestion();
        assert_eq!(app.stash_message, "From AI");
    });

    // A commit made in the meantime leaves the message empty, but this one was written for that commit.
    app.update(cx, |app, _| (app.summary, app.description) = Default::default());
    ai(&app, cx, |app, cx| {
        app.generate_commit_message_ai(cx);
        repo.git(&["commit", "-qam", "two"]);
    });
    app.read_with(cx, |app, _| assert!(app.summary.is_empty() && app.ai_suggestion.is_some()));
}

#[test]
fn a_cut_diff_is_never_silent() {
    let server = TestServer::with_routes(&[]);
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    for name in ["a.txt", "b.txt", "c.txt"] {
        repo.write(name, &format!("line of {name}\n").repeat(400));
    }
    repo.git(&["add", "."]);
    let cx = &mut TestAppContext::single();
    let app = open(&repo, &server, cx);
    app.update(cx, |app, _| app.session.preferences.ai.max_diff_size = Some(8_000));
    let toast = |app: &Ui, cx: &mut TestAppContext| {
        app.update(cx, |app, _| {
            let shown = app.toasts.iter().find(|toast| toast.variant == ToastVariant::Warning).map(|toast| toast.content.clone());
            app.toasts.clear();
            shown
        })
    };
    let missing = "Left out: the end of b.txt, and all of c.txt.";

    // A message has no page of its own, so the warning stays in the corner.
    reply(&server, "<summary>Add lines</summary>");
    for action in [App::generate_commit_message_ai as fn(&mut App, &mut Context<App>), App::generate_stash_message_ai] {
        ai(&app, cx, action);
        assert_ok(&app, cx);
        assert!(toast(&app, cx).unwrap().contains(missing));
    }
    app.read_with(cx, |app, _| assert!(app.summary == "Add lines" && app.stash_message == "Add lines"));
    let sent = server.requests().pop().unwrap();
    assert!(sent.contains("The diff was cut here to fit") && !sent.contains("line of c.txt"));

    // The plan for commits, reviews and explanations show it above the result.
    reply(&server, r#"{"commits":[{"summary":"All","hunks":["H1","H2","H3"]}]}"#);
    ai(&app, cx, |app, cx| app.compose_commits_ai(cx));
    app.update(cx, |app, _| assert!(app.ai_compose.take().unwrap().warning.unwrap().contains("the first 8 KB")));
    reply(&server, "Looks good.");
    ai(&app, cx, |app, cx| app.review_staged_ai(None, cx));
    let warning = |app: &Ui, cx: &mut TestAppContext| app.read_with(cx, |app, _| app.ai_result_tab.as_ref().unwrap().warning.clone());
    assert!(warning(&app, cx).unwrap().contains(missing));
    repo.git(&["commit", "-qm", "big"]);
    refresh(&app, cx);
    for action in [App::explain_commit_ai as fn(&mut App, &mut Context<App>), App::review_selected_commit_ai, App::recompose_commit_ai] {
        app.update(cx, |app, _| app.select_commit(0));
        reply(&server, r#"{"commits":[{"summary":"All","hunks":["H1","H2","H3"]}]}"#);
        ai(&app, cx, action);
        assert!(warning(&app, cx).unwrap().contains("the first"));
    }
    app.update(cx, |app, _| assert!(app.ai_compose.take().unwrap().warning.is_some()));

    // With room for all of it there is nothing to warn about.
    app.update(cx, |app, _| app.session.preferences.ai.max_diff_size = None);
    ai(&app, cx, App::review_selected_commit_ai);
    assert_ok(&app, cx);
    assert_eq!(warning(&app, cx), None);
    assert!(server.requests().pop().unwrap().contains("line of c.txt"));
    assert_eq!(toast(&app, cx), None);
}
