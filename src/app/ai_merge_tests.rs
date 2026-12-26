//! Resolving whole merges and rebases with AI, against a local stand-in server.

use super::mouse_tests::{bounds, click};
use super::state_tests::Fixture;
use super::window_tests::{keys, open, settle, started, type_text, with, Win};
use crate::test_server::TestServer;
use crate::*;
use git::PendingOperation;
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
        config.api_key = "test-key".into();
        config.timeout_secs = 10;
        config.max_diff_size = Some(100_000); // Auto would also ask the server about the model.
    });
}

/// Waits for Git and for the AI, including requests that follow on their own.
fn finish(win: Win, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        settle(win, cx);
        cx.background_executor.advance_clock(Duration::from_millis(45));
        cx.run_until_parked();
        if !with(win, cx, |app| app.task.is_some() || app.ai_merge_running()) {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "AI work did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ask(win: Win, cx: &mut TestAppContext) {
    with(win, cx, |app| {
        app.error = false;
        app.toggle_ai_merge();
    });
    finish(win, cx);
}

/// The text of the newest request.
fn prompt(server: &TestServer) -> String {
    let request = server.requests().pop().unwrap();
    let json: serde_json::Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
    json.pointer("/messages/0/content").unwrap().as_str().unwrap().into()
}

fn commit(repo: &Fixture, files: &[(&str, &str)], message: &str) {
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-m", message]);
}

const MIDDLE: &str = "3\n4\n5\n6\n7\n8\n9\n";

/// `main` and `topic` conflict twice in `code.rs`, `main` deletes `old.rs` which `topic` changed,
/// and `main` renames a function that only `topic`'s new file `user.rs` still uses.
fn conflicted() -> Fixture {
    let repo = started();
    let code = |first: &str, last: &str| format!("{first}\r\n{}{last}\r\n", MIDDLE.replace('\n', "\r\n"));
    commit(&repo, &[("code.rs", &code("one", "ten")), ("old.rs", "old\n")], "Base");
    repo.git(&["switch", "-c", "topic"]);
    commit(&repo, &[("code.rs", &code("topic one", "topic ten")), ("old.rs", "old\nmore\n"), ("user.rs", "fn main() {\n    start();\n}\n")], "Topic work\n\nExplains the topic.");
    repo.git(&["switch", "main"]);
    repo.git(&["rm", "old.rs"]);
    commit(&repo, &[("code.rs", &code("main one", "main ten")), ("lib.rs", "fn begin() {}\n")], "Rename start to begin");
    repo.write(".git/info/exclude", "secret.env\n");
    repo.write("secret.env", "PASSWORD=hunter2\n");
    repo
}

fn merging(cx: &mut TestAppContext, repo: &Fixture, server: &TestServer) -> Win {
    let win = open(cx, &[&repo.root]);
    enable(win, cx, server);
    with(win, cx, |app| app.action("Merge branch", &["merge", "--no-edit", "topic"]));
    settle(win, cx);
    with(win, cx, |app| {
        assert_eq!(app.repo.pending_operation, Some(PendingOperation::Merge), "{}", app.notice);
        app.toasts.clear();
    });
    win
}

const GOOD: &str = "@@GS SUMMARY\nBoth sides renamed the ends.\n\
@@GS FILE code.rs\n@@GS WHY high\nCombined both.\n\
@@GS CONFLICT 1\nmain one\ntopic one\n@@GS CONFLICT 2\ntopic ten\n\
@@GS FILE old.rs\n@@GS WHY medium\nIt was removed on purpose.\n@@GS TAKE ours\n\
@@GS EDIT user.rs\nstart was renamed.\n@@GS FIND\n    start();\n@@GS REPLACE\n    begin();\n@@GS DONE";

fn state(repo: &Fixture) -> [String; 3] {
    [repo.git(&["ls-files", "--stage"]), repo.git(&["status", "--porcelain"]), repo.read("code.rs") + &repo.read("user.rs")]
}

fn resolved_merge(repo: &Fixture) {
    let middle = MIDDLE.replace('\n', "\r\n");
    assert_eq!(repo.read("code.rs"), format!("main one\r\ntopic one\r\n{middle}topic ten\r\n"));
    assert_eq!(repo.read("user.rs"), "fn main() {\n    begin();\n}\n");
    assert!(!repo.dir.path().join("old.rs").exists());
}

#[test]
fn a_whole_merge_is_resolved_reviewed_and_finished() {
    let repo = conflicted();
    let before = repo.git(&["rev-parse", "HEAD"]);
    let server = answers(&[GOOD]);
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    let conflicts = state(&repo);
    click(win, cx, "ai-merge");
    finish(win, cx);
    assert_eq!(state(&repo), conflicts, "a plan alone changes nothing");
    let sent = prompt(&server);
    for needed in [
        "OURS is main", "Topic work", "Explains the topic.", "Rename start to begin",
        "[[ CONFLICT 2: THEIRS ]]\ntopic ten", "The file does not exist on this side",
        "user.rs (changed by THEIRS)", "lib.rs (changed by OURS)", "+    start();", "+fn begin() {}",
        "Changes THEIRS made since the common version",
    ] {
        assert!(sent.contains(needed), "missing {needed:?} in:\n{sent}");
    }
    assert!(!sent.contains("hunter2") && !sent.contains("secret.env"));

    // Everything is on screen, and closing the review keeps it.
    for id in ["ai-merge-apply", "ai-merge-apply-continue", "ai-merge-file-0", "ai-merge-file-2"] {
        assert!(bounds(win, cx, id).is_some(), "{id}");
    }
    keys(win, cx, "escape");
    assert!(bounds(win, cx, "ai-merge-apply").is_none());
    click(win, cx, "ai-merge");
    finish(win, cx);
    assert_eq!(server.requests().len(), 1, "the finished plan is shown again");

    click(win, cx, "ai-merge-apply-continue");
    finish(win, cx);
    with(win, cx, |app| {
        assert!(!app.error, "{}", app.notice);
        assert!(app.repo.pending_operation.is_none() && !app.repo.has_conflicts());
        assert!(app.ai_merge_plan().is_none());
    });
    resolved_merge(&repo);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    assert_eq!(repo.git(&["rev-parse", "HEAD^1"]), before);
    assert_eq!(repo.git(&["rev-parse", "HEAD^2"]), repo.git(&["rev-parse", "topic"]));
    with(win, cx, App::perform_undo);
    finish(win, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
}

#[test]
fn only_the_chosen_files_are_applied() {
    let repo = conflicted();
    let server = answers(&[&GOOD.replace("WHY medium", "WHY low")]);
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    ask(win, cx);
    with(win, cx, |app| {
        let plan = app.ai_merge_plan().unwrap();
        let shown: Vec<_> = plan.files.iter().map(|file| (file.path.as_str(), file.selected)).collect();
        assert_eq!(shown, [("old.rs", false), ("code.rs", true), ("user.rs", true)], "unsure answers come first and must be accepted");
        assert!(!app.ai_merge_covers_all());
        app.apply_ai_merge(true);
        assert!(app.task.is_none(), "cannot continue with a conflict left");
    });
    click(win, cx, "ai-merge-apply");
    finish(win, cx);
    with(win, cx, |app| {
        assert!(!app.error, "{}", app.notice);
        let left: Vec<_> = app.repo.files.iter().filter(|file| file.is_conflicted()).map(|file| file.path.clone()).collect();
        assert_eq!(left, ["old.rs"]);
        assert_eq!(app.ai_merge_plan().unwrap().files.len(), 1, "the rest of the plan stays");
        app.toggle_ai_merge();
    });
    click(win, cx, "ai-merge-file-0");
    click(win, cx, "ai-merge-apply-continue");
    finish(win, cx);
    with(win, cx, |app| assert!(app.repo.pending_operation.is_none(), "{}", app.notice));
    resolved_merge(&repo);
}

#[test]
fn a_rebase_is_followed_from_stop_to_stop() {
    let repo = started();
    repo.git(&["switch", "-c", "topic"]);
    commit(&repo, &[("a.txt", "first\n")], "First step");
    commit(&repo, &[("a.txt", "second\n")], "Second step");
    repo.git(&["switch", "main"]);
    commit(&repo, &[("a.txt", "main\n")], "Main work");
    repo.git(&["switch", "topic"]);
    let before = repo.git(&["rev-parse", "HEAD"]);
    let step = |text: &str, why: &str| format!("@@GS SUMMARY\n{why}\n@@GS FILE a.txt\n@@GS WHY high\n{why}\n@@GS CONFLICT 1\n{text}\n@@GS DONE");
    let server = answers(&[&step("main\nfirst", "Kept main first."), &step("main\nsecond", "Same order again.")]);
    let cx = &mut TestAppContext::single();
    let win = open(cx, &[&repo.root]);
    enable(win, cx, &server);
    with(win, cx, |app| app.rebase_onto("refs/heads/main"));
    settle(win, cx);
    ask(win, cx);
    let sent = prompt(&server);
    for needed in ["Branch topic is being rebased onto", "Main work", "(step 1 of 2)", "names are swapped", "Second step", "[[ CONFLICT 1: OURS ]]\nmain"] {
        assert!(sent.contains(needed), "missing {needed:?} in:\n{sent}");
    }
    click(win, cx, "ai-merge-apply-continue");
    finish(win, cx);
    assert_eq!(server.requests().len(), 2, "the next stop is sent at once");
    let sent = prompt(&server);
    assert!(sent.contains("(step 2 of 2)") && sent.contains("Kept main first."), "{sent}");
    assert_eq!(repo.read("a.txt").matches("<<<<<<<").count(), 1, "the second step waits for a review");
    click(win, cx, "ai-merge-apply-continue");
    finish(win, cx);
    with(win, cx, |app| assert!(!app.error && app.repo.pending_operation.is_none(), "{}", app.notice));
    assert_eq!(repo.git(&["log", "--format=%s"]), "Second step\nFirst step\nMain work\none");
    assert_eq!((repo.read("a.txt"), repo.git(&["show", "HEAD~1:a.txt"])), ("main\nsecond\n".into(), "main\nfirst".into()));
    assert_eq!(server.requests().len(), 2);
    with(win, cx, App::perform_undo);
    finish(win, cx);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
}

#[test]
fn the_ai_can_read_and_search_tracked_files_only() {
    let repo = conflicted();
    let server = answers(&["@@GS READ lib.rs\n@@GS READ secret.env\n@@GS READ ../outside\n@@GS SEARCH start()\n@@GS SEARCH hunter2\n@@GS DONE", GOOD]);
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    ask(win, cx);
    with(win, cx, |app| assert!(app.ai_merge_open(), "{}", app.notice));
    let sent = prompt(&server);
    let asked = sent.split_once("## What you asked for").unwrap().1;
    assert!(asked.contains("### lib.rs\nfn begin() {}"), "{asked}");
    assert!(asked.contains("user.rs:2:    start();"), "{asked}");
    assert_eq!(asked.matches("no tracked file").count(), 2, "{asked}");
    assert!(asked.contains("hunter2\nNothing found.") && !asked.contains("PASSWORD"), "{asked}");
}

#[test]
fn a_faulty_answer_is_corrected_once_and_never_applied() {
    let markers = GOOD.replace("topic ten", "<<<<<<< x\ntopic ten\n=======\n>>>>>>> y");
    let missing = GOOD.replace("@@GS CONFLICT 2\ntopic ten\n", "");
    let twice = GOOD.replace("    start();\n@@GS REPLACE", "nowhere\n@@GS REPLACE");
    let fix = "@@GS FILE code.rs\n@@GS WHY high\nCombined both.\n@@GS CONFLICT 1\nmain one\ntopic one\n@@GS CONFLICT 2\ntopic ten\n@@GS EDIT user.rs\nx\n@@GS FIND\n    start();\n@@GS REPLACE\n    begin();\n@@GS DONE";
    let cut = &GOOD[..GOOD.find("topic ten").unwrap() + 3];
    let rest = GOOD.split_once("Combined both.").map(|(_, rest)| format!("@@GS FILE code.rs\n@@GS WHY high\nx{rest}")).unwrap();
    for (name, first, second, problem) in [
        ("markers", markers.as_str(), fix, "conflict markers"),
        ("missing", &missing, fix, "CONFLICT 2 has no answer"),
        ("edit", &twice, fix, "exactly once"),
        ("cut off", cut, &rest, "cut off before DONE"),
    ] {
        let repo = conflicted();
        let server = answers(&[first, second]);
        let cx = &mut TestAppContext::single();
        let win = merging(cx, &repo, &server);
        ask(win, cx);
        assert_eq!(server.requests().len(), 2, "{name}");
        assert!(prompt(&server).contains(problem), "{name}: {}", prompt(&server));
        with(win, cx, |app| {
            let plan = app.ai_merge_plan().unwrap_or_else(|| panic!("{name}: {}", app.notice));
            assert!(plan.left.is_empty(), "{name}: {:?}", plan.left);
            app.apply_ai_merge(true);
        });
        finish(win, cx);
        with(win, cx, |app| assert!(!app.error, "{name}: {}", app.notice));
        resolved_merge(&repo);

        // The same mistake twice leaves the file to the user.
        let repo = conflicted();
        let server = answers(&[first, first]);
        let win = merging(cx, &repo, &server);
        let before = state(&repo);
        ask(win, cx);
        assert_eq!(server.requests().len(), 2, "{name}");
        with(win, cx, |app| match app.ai_merge_plan() {
            Some(plan) => assert!(!plan.left.is_empty(), "{name}"),
            None => assert!(app.error && app.notice.contains("no usable answer"), "{name}: {}", app.notice),
        });
        assert_eq!(state(&repo), before, "{name}");
    }
}

#[test]
fn an_outdated_plan_changes_nothing() {
    type Change = fn(&Fixture);
    let changes: [(&str, Change, &str); 4] = [
        ("edited", |repo| repo.write("code.rs", "by hand\n"), "code.rs"),
        ("kept file edited", |repo| repo.write("old.rs", "by hand\n"), "old.rs"),
        ("follow-up edited", |repo| repo.write("user.rs", "by hand\n"), "user.rs"),
        ("resolved elsewhere", |repo| {
            repo.git(&["checkout", "--ours", "code.rs"]);
            repo.git(&["add", "code.rs"]);
        }, "code.rs"),
    ];
    for (name, change, reason) in changes {
        let repo = conflicted();
        let server = answers(&[GOOD]);
        let cx = &mut TestAppContext::single();
        let win = merging(cx, &repo, &server);
        ask(win, cx);
        change(&repo);
        let before = state(&repo);
        let old = std::fs::read(repo.dir.path().join("old.rs")).unwrap();
        with(win, cx, |app| {
            app.apply_ai_merge(true);
            assert!(app.task.is_none() && app.error && app.notice.contains(reason), "{name}: {}", app.notice);
        });
        assert_eq!(state(&repo), before, "{name}");
        assert_eq!(std::fs::read(repo.dir.path().join("old.rs")).unwrap(), old, "{name}");
    }
}

#[test]
fn work_done_by_hand_is_left_alone() {
    let repo = conflicted();
    let server = answers(&["@@GS FILE code.rs\n@@GS WHY high\nx\n@@GS TAKE theirs\n@@GS EDIT user.rs\nx\n@@GS FIND\nstart\n@@GS REPLACE\nbegin\n@@GS EDIT secret.env\nx\n@@GS FIND\nhunter2\n@@GS REPLACE\nx\n@@GS DONE", "@@GS DONE"]);
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    repo.write("old.rs", "edited by hand\n");
    repo.write("user.rs", "mine: start\n");
    ask(win, cx);
    with(win, cx, |app| {
        let plan = app.ai_merge_plan().unwrap();
        assert_eq!(plan.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["code.rs"]);
        let left = |path: &str, reason: &str| plan.left.iter().any(|(found, why)| found == path && why.contains(reason));
        assert!(left("old.rs", "already edited") , "{:?}", plan.left);
        assert!(!app.ai_merge_covers_all());
        app.apply_ai_merge(false);
    });
    finish(win, cx);
    assert_eq!((repo.read("old.rs"), repo.read("user.rs"), repo.read("secret.env")), ("edited by hand\n".into(), "mine: start\n".into(), "PASSWORD=hunter2\n".into()));
    assert!(repo.read("code.rs").starts_with("topic one\r\n"), "taking a side takes it in every conflict");
}

#[test]
fn asking_again_sends_the_wishes_and_the_earlier_answer() {
    let repo = conflicted();
    let better = GOOD.replace("topic ten", "main ten");
    let server = answers(&[GOOD, &better]);
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    ask(win, cx);
    click(win, cx, "ai-merge-again");
    with(win, cx, |app| assert!(app.error && !app.ai_merge_running(), "nothing to say yet"));
    with(win, cx, |app| {
        app.editing = Some(Field::AiMergeGuidance);
        app.cursor = 0;
        app.selection_anchor = 0;
    });
    type_text(win, cx, "keep main ten");
    keys(win, cx, "enter");
    finish(win, cx);
    let sent = prompt(&server);
    assert!(sent.contains("wants this instead\nkeep main ten") && sent.contains("earlier: CONFLICT 2\ntopic ten"), "{sent}");
    with(win, cx, |app| {
        assert!(app.ai_merge.guidance.is_empty() && app.ai_merge_open());
        // Fine-tune one file by hand.
        app.edit_ai_resolution("code.rs");
        let edit = app.merge.as_mut().expect("the conflict editor");
        assert!(edit.text.contains("main ten") && !edit.has_conflict_markers());
        edit.text = edit.text.replace("main ten", "eleven");
        app.save_merge_conflict();
    });
    finish(win, cx);
    assert!(repo.read("code.rs").ends_with("eleven\r\n"));
    with(win, cx, |app| {
        let left: Vec<_> = app.ai_merge_plan().unwrap().files.iter().map(|file| file.path.clone()).collect();
        assert_eq!(left, ["old.rs", "user.rs"], "a file saved by hand leaves the plan");
    });
}

#[test]
fn nothing_is_sent_or_shown_when_it_should_not_be() {
    let repo = conflicted();
    let other = started();
    let server = answers(&[GOOD, GOOD]);
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    with(win, cx, |app| {
        app.session.preferences.ai.enabled = false;
        app.toggle_ai_merge();
        assert!(app.settings && !app.ai_merge_running());
        app.settings = false;
        app.session.preferences.ai.enabled = true;
        // A cancelled answer never appears.
        app.toggle_ai_merge();
        assert!(app.ai_merge_running() && app.ai_busy);
        let cancelled = app.ai_merge.job.as_ref().unwrap().cancelled.clone();
        app.toggle_ai_merge();
        assert!(cancelled.load(std::sync::atomic::Ordering::Relaxed), "the request loop is told to stop");
        assert!(!app.ai_merge_running() && !app.ai_busy && app.ai_generation_toast.is_none());
    });
    std::thread::sleep(Duration::from_millis(300));
    finish(win, cx);
    with(win, cx, |app| assert!(app.ai_merge_plan().is_none()));

    // A plan waits for its own repository.
    with(win, cx, |app| {
        app.toggle_ai_merge();
        app.open(other.root.clone());
    });
    finish(win, cx);
    with(win, cx, |app| {
        assert_eq!(app.repo.root, other.root);
        assert!(!app.ai_merge_open() && !app.ai_busy);
        app.apply_ai_merge(false);
        assert!(app.task.is_none());
        app.open(repo.root.clone());
    });
    finish(win, cx);
    with(win, cx, |app| {
        app.toggle_ai_merge();
        assert!(app.ai_merge_open() && app.ai_merge_plan().is_some());
    });
}

#[test]
fn cancelling_stops_between_requests() {
    let repo = conflicted();
    assert!(git::run(&repo.root, &["merge", "topic"]).is_err());
    let server = answers(&["@@GS READ lib.rs\n@@GS DONE", GOOD]);
    let request = crate::ai_merge::Request {
        root: repo.root.clone(),
        config: ai::AiConfig { enabled: true, endpoint: format!("{}/v1", server.url), model: "test-model".into(), max_diff_size: Some(100_000), ..Default::default() },
        guidance: String::new(),
        previous: String::new(),
        decisions: Vec::new(),
    };
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Cancel as soon as the first request starts.
    let stop = flag.clone();
    let status: ai::StatusReporter = std::sync::Arc::new(move |text| {
        if text.starts_with("Resolving") {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
    let error = crate::ai_merge::resolve(&request, status.clone(), flag.clone()).err().unwrap();
    assert_eq!((error.as_str(), server.requests().len()), ("Cancelled", 1));
    assert!(crate::ai_merge::resolve(&request, status, flag).is_err());
    assert_eq!(server.requests().len(), 1, "nothing is sent after cancelling");
}

#[test]
fn large_merges_are_split_and_every_file_is_answered() {
    let repo = started();
    let names: Vec<String> = (0..6).map(|n| format!("f{n}.txt")).collect();
    let all = |text: &str| names.iter().map(|name| (name.as_str(), format!("{text} {}\n", "x".repeat(3000)))).collect::<Vec<_>>();
    let write = |text: &str| {
        let files = all(text);
        commit(&repo, &files.iter().map(|(name, text)| (*name, text.as_str())).collect::<Vec<_>>(), text);
    };
    write("base");
    repo.git(&["switch", "-c", "topic"]);
    write("topic");
    repo.git(&["switch", "main"]);
    write("main");
    let reply: String = names.iter().map(|name| format!("@@GS FILE {name}\n@@GS WHY high\nx\n@@GS CONFLICT 1\nboth\n")).collect();
    let server = TestServer::with_routes(&[]);
    server.route(CHAT, 200, &body(&format!("{reply}@@GS DONE")));
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    ask(win, cx);
    assert!(server.requests().len() > 1, "one answer could not hold everything");
    with(win, cx, |app| {
        assert_eq!(app.ai_merge_plan().unwrap().files.len(), 6);
        app.apply_ai_merge(true);
    });
    finish(win, cx);
    with(win, cx, |app| assert!(!app.error && app.repo.pending_operation.is_none(), "{}", app.notice));
    assert!(names.iter().all(|name| repo.read(name) == "both\n"));
}

#[test]
fn every_kind_of_stop_is_explained_correctly() {
    let setup = || {
        let repo = started();
        commit(&repo, &[("a.txt", "base\n")], "Base text");
        repo.git(&["switch", "-c", "topic"]);
        commit(&repo, &[("a.txt", "topic\n")], "Topic text");
        repo.git(&["switch", "main"]);
        commit(&repo, &[("a.txt", "main\n")], "Main text");
        repo
    };
    type Start = fn(&Fixture) -> Result<String, String>;
    let cases: [(&str, Start, &[&str]); 4] = [
        ("cherry-pick", |repo| git::run(&repo.root, &["cherry-pick", "topic"]), &["Topic text is being cherry-picked onto main", "THEIRS is the picked commit", "OURS ]]\nmain\n", "THEIRS ]]\ntopic\n", "Main text"]),
        ("revert", |repo| git::run(&repo.root, &["revert", "--no-edit", "HEAD~1"]), &["Base text is being reverted on main", "THEIRS is the state from before", "THEIRS ]]\none\n", "Main text"]),
        ("squash", |repo| git::run(&repo.root, &["merge", "--squash", "topic"]), &["a squash merge", "Topic text", "THEIRS ]]\ntopic\n"]),
        ("stash", |repo| {
            repo.write("a.txt", "stashed\n");
            repo.git(&["stash"]);
            repo.write("a.txt", "newer\n");
            repo.git(&["commit", "-am", "Newer"]);
            git::run(&repo.root, &["stash", "pop"])
        }, &["(a stash,", "THEIRS ]]\nstashed\n"]),
    ];
    for (name, start, needed) in cases {
        let repo = setup();
        assert!(start(&repo).is_err(), "{name} must conflict");
        let context = git::conflict_context(&repo.root).unwrap();
        let all = format!("{}\n{}\n{}\n{}", context.overview, context.history, context.files[0].describe(true), context.files[0].changes);
        for text in needed {
            assert!(all.contains(text), "{name}: missing {text:?} in:\n{all}");
        }
        // The whole way through, also where no operation is in progress.
        let server = answers(&["@@GS FILE a.txt\n@@GS WHY high\nx\n@@GS CONFLICT 1\nfixed\n@@GS DONE"]);
        let cx = &mut TestAppContext::single();
        let win = open(cx, &[&repo.root]);
        enable(win, cx, &server);
        ask(win, cx);
        let id = if context.operation.is_some() { "ai-merge-apply-continue" } else { "ai-merge-apply" };
        click(win, cx, id);
        finish(win, cx);
        with(win, cx, |app| assert!(!app.error && app.repo.pending_operation.is_none() && !app.repo.has_conflicts(), "{name}: {}", app.notice));
        assert_eq!(repo.read("a.txt"), "fixed\n", "{name}");
    }
}

#[test]
fn binary_files_take_a_side_and_links_are_left_alone() {
    let repo = started();
    let put = |bytes: &[u8]| std::fs::write(repo.dir.path().join("pic.bin"), bytes).unwrap();
    #[cfg(unix)]
    let link = |target: &str| {
        let _ = std::fs::remove_file(repo.dir.path().join("link"));
        std::os::unix::fs::symlink(target, repo.dir.path().join("link")).unwrap();
    };
    #[cfg(not(unix))]
    let link = |_: &str| {};
    for (branch, bytes) in [("base", b"\0base"), ("topic", b"\0topi"), ("main", b"\0main")] {
        if branch == "topic" {
            repo.git(&["switch", "-c", "topic"]);
        } else if branch == "main" {
            repo.git(&["switch", "main"]);
        }
        put(bytes);
        link(branch);
        commit(&repo, &[], branch);
    }
    let server = answers(&["@@GS FILE pic.bin\n@@GS WHY medium\nx\n@@GS TAKE theirs\n@@GS DONE"]);
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    ask(win, cx);
    assert!(prompt(&server).contains("Binary file, 5 bytes"));
    with(win, cx, |app| {
        #[cfg(unix)]
        assert!(app.ai_merge_plan().unwrap().left.iter().any(|(path, why)| path == "link" && why.contains("symbolic link")));
        app.apply_ai_merge(false);
    });
    finish(win, cx);
    assert_eq!(std::fs::read(repo.dir.path().join("pic.bin")).unwrap(), b"\0topi");
}

/// `main` and `topic` conflict in `new.txt`, which was `old.txt` before they parted, where a crash was fixed.
/// `private` has a commit that belongs to neither side.
fn with_history() -> (Fixture, [String; 4]) {
    let repo = started();
    let long = "a\nb\nc\nd\ne\nf\ng\nh\n";
    let head = |repo: &Fixture| repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    commit(&repo, &[("old.txt", &format!("fast()\n{long}")), ("other.txt", "unrelated\n")], "Add old");
    commit(&repo, &[("old.txt", &format!("slow()\n{long}"))], "Remove fast\n\nIt crashed on empty input.");
    let fixed = head(&repo);
    repo.git(&["mv", "old.txt", "new.txt"]);
    commit(&repo, &[], "Rename old to new");
    repo.git(&["switch", "-c", "private"]);
    commit(&repo, &[("private.txt", "hunter2\n")], "Private work");
    let private = head(&repo);
    repo.git(&["switch", "-c", "topic", "main"]);
    commit(&repo, &[("new.txt", &format!("topic()\n{long}"))], "Topic text");
    let topic = head(&repo);
    repo.git(&["switch", "main"]);
    commit(&repo, &[("new.txt", &format!("main()\n{long}"))], "Main text");
    let main = head(&repo);
    (repo, [fixed, private, topic, main])
}

#[test]
fn history_lookups_stay_inside_the_two_sides() {
    let (repo, [fixed, private, topic, main]) = with_history();
    let root = &repo.root;
    assert!(git::run(root, &["merge", "topic"]).is_err());
    let tips = git::conflict_context(root).unwrap().tips;
    assert_eq!(tips, [main.clone(), topic.clone()]);

    let (name, text) = git::commit_for_ai(root, &tips, &fixed[..8], None).unwrap();
    assert!(name.ends_with("Remove fast"), "{name}");
    assert!(text.contains("It crashed on empty input.") && text.contains("-fast()\n+slow()"), "{text}");
    let email = repo.git(&["log", "-1", "--format=%ae"]);
    assert!(!email.trim().is_empty() && !text.contains(email.trim()), "{text}");
    assert!(git::commit_for_ai(root, &tips, &topic, Some("new.txt")).unwrap().1.contains("+topic()"));
    assert!(git::commit_for_ai(root, &tips, &fixed, Some("other.txt")).unwrap_err().contains("did not change"));
    let blob = repo.git(&["rev-parse", "HEAD:new.txt"]);
    for refused in [private.as_str(), "HEAD", "private", "main~1", "--all", "", "abc", "deadbeef", blob.trim()] {
        let result = git::commit_for_ai(root, &tips, refused, None);
        assert!(result.as_ref().is_err_and(|error| error.contains("not a commit in the history")), "{refused}: {result:?}");
    }

    let history = git::file_history_for_ai(root, &tips, "new.txt");
    for title in ["Main text", "Topic text", "Rename old to new", "Remove fast", "Add old"] {
        assert_eq!(history.matches(title).count(), 1, "{title}: {history}");
    }
    assert!(history.contains("old.txt\tnew.txt"), "{history}");
    let found = git::text_history_for_ai(root, &tips, "fast()", 100);
    assert!(found.contains("Add old") && found.contains("Remove fast") && !found.contains("Topic"), "{found}");
    // Main text, Topic text and the rename are the newest three.
    let found = git::text_history_for_ai(root, &tips, "fast()", 3);
    assert_eq!(found, "Nothing found.\n(Only about the newest 3 commits were searched.)");
    for hidden in [git::text_history_for_ai(root, &tips, "hunter2", 100), git::file_history_for_ai(root, &tips, "private.txt")] {
        assert_eq!(hidden, "Nothing found.");
    }
}

#[test]
fn history_lookups_know_the_sides_of_every_operation() {
    let (repo, [_, _, topic, main]) = with_history();
    repo.git(&["switch", "topic"]);
    commit(&repo, &[("later.txt", "later\n")], "Later work");
    let later = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();
    assert!(git::run(&repo.root, &["rebase", "main"]).is_err());
    let tips = git::conflict_context(&repo.root).unwrap().tips;
    assert_eq!(tips, [main.clone(), topic.clone()]);
    assert!(git::commit_for_ai(&repo.root, &tips, &later, None).is_err(), "a commit that is replayed later is not part of this step");
    repo.git(&["rebase", "--abort"]);
    repo.git(&["switch", "main"]);
    for args in [&["cherry-pick", topic.as_str()][..], &["merge", "--squash", topic.as_str()]] {
        assert!(git::run(&repo.root, args).is_err());
        assert_eq!(git::conflict_context(&repo.root).unwrap().tips, [main.clone(), topic.clone()], "{args:?}");
        repo.git(&["reset", "--hard"]);
    }
}

#[test]
fn the_ai_can_look_at_history_and_the_review_lists_it() {
    let (repo, [fixed, private, ..]) = with_history();
    let first = "@@GS HISTORY new.txt\n@@GS CHANGED fast()\n@@GS DONE";
    let second = format!("@@GS COMMIT {fixed}\n@@GS COMMIT {fixed} old.txt\n@@GS COMMIT {private}\n@@GS DONE");
    let last = "@@GS FILE new.txt\n@@GS WHY high\nfast crashed.\n@@GS CONFLICT 1\nboth()\n@@GS DONE";
    let server = answers(&[first, &second, last]);
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    ask(win, cx);
    assert_eq!(server.requests().len(), 3);
    let sent = prompt(&server);
    for needed in ["### History of new.txt\n", "### Commits that added or removed: fast()\n", "It crashed on empty input.", "-fast()\n+slow()"] {
        assert!(sent.contains(needed), "missing {needed:?} in:\n{sent}");
    }
    assert!(!sent.contains("hunter2") && !sent.contains("Private work"), "{sent}");
    with(win, cx, |app| {
        let opened = &app.ai_merge_plan().unwrap().opened;
        assert!(opened.len() == 1 && opened[0].ends_with("Remove fast"), "{opened:?}");
    });
    assert!(bounds(win, cx, "ai-merge-opened").is_some());
}

#[test]
fn endless_lookups_end_with_an_answer() {
    let (repo, _) = with_history();
    let big = "word ".repeat(200) + "\n";
    commit(&repo, &[("big.txt", &big.repeat(400))], "Big");
    let server = TestServer::with_routes(&[]);
    server.route(CHAT, 200, &body("@@GS READ big.txt\n@@GS DONE"));
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    ask(win, cx);
    let sent = prompt(&server);
    assert!(sent.contains("You cannot look at any more."));
    // The first request may use the limit once, and everything looked up may use it once more.
    let limit = with(win, cx, |app| ai_limits::merge_limit(&app.session.preferences.ai, None));
    assert!(sent.len() < limit * 2 + 2000, "{} bytes", sent.len());
    with(win, cx, |app| assert!(app.error && app.ai_merge_plan().is_none(), "{}", app.notice));
}

#[test]
fn a_shortened_prompt_is_mentioned_in_the_review() {
    let repo = conflicted();
    let server = TestServer::with_routes(&[("/v1/models", r#"{"data":[{"id":"test-model","context_length":8000}]}"#)]);
    server.route(CHAT, 200, &body(GOOD));
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    ask(win, cx);
    with(win, cx, |app| assert!(app.ai_merge_plan().unwrap().shortened.is_empty()));
    assert!(bounds(win, cx, "ai-merge-shortened").is_none());
    with(win, cx, |app| {
        let config = &mut app.session.preferences.ai;
        config.max_diff_size = None;
        config.global_instructions = "Keep it short.\n".repeat(2_000);
        app.ai_merge.guidance = "Prefer main".into();
        app.ask_ai_merge_again();
    });
    finish(win, cx);
    assert!(prompt(&server).contains("Prefer main") && prompt(&server).len() <= 16_000, "the size follows the model");
    with(win, cx, |app| assert_eq!(app.ai_merge_plan().unwrap().shortened[0], "Instructions from the developer"));
    assert!(bounds(win, cx, "ai-merge-shortened").is_some());
}

#[test]
fn cancelling_ends_the_open_request() {
    let repo = conflicted();
    let server = answers(&[]);
    let (url, asks, drops) = super::ai_action_tests::silent_server();
    let cx = &mut TestAppContext::single();
    let win = merging(cx, &repo, &server);
    with(win, cx, |app| {
        app.session.preferences.ai.endpoint = url;
        app.session.preferences.ai.timeout_secs = 60;
        app.toggle_ai_merge();
    });
    asks.recv_timeout(super::ai_action_tests::SOON).expect("the request was sent");
    let id = with(win, cx, |app| app.ai_generation_toast.unwrap());
    click(win, cx, &format!("toast-action-{id}"));
    drops.recv_timeout(super::ai_action_tests::SOON).expect("the connection is closed");
    with(win, cx, |app| assert!(!app.ai_merge_running() && !app.ai_busy));
}
