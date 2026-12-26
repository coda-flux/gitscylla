//! Drives the GitLab and Launchpad actions against a local stand-in server.
//! Test builds keep tokens in memory, so the real Keychain is never touched.

use super::state_tests::{finish_task, Fixture};
use crate::test_server::TestServer;
use crate::*;
use git::ops_tests::commit_file;
use gpui::TestAppContext;

type Ui = gpui::Entity<App>;

const TOKEN: &str = "test-token";
const PROJECT: &str = r#"{"id":7,"name":"app","path_with_namespace":"group/app","ssh_url_to_repo":"git@host:group/app.git"}"#;
const PROJECT_PATH: &str = "/api/v4/projects/group%2Fapp";
const MRS: &str = "/api/v4/projects/7/merge_requests";
const PIPELINES: &str = "/api/v4/projects/7/pipelines";
const ISSUES: &str = "/api/v4/projects/7/issues";
const MR_5: &str = r#"{"iid":5,"project_id":7,"title":"Add search","state":"opened","source_branch":"search","target_branch":"main"}"#;
const LAUNCHPAD_MRS: &str = "/api/v4/merge_requests";

fn mr(iid: u64) -> gitlab::GitLabMergeRequest {
    serde_json::from_str(&MR_5.replace("\"iid\":5", &format!("\"iid\":{iid}"))).unwrap()
}

fn pipeline(id: u64, sha: &str, status: &str, updated: &str) -> String {
    format!(r#"{{"id":{id},"sha":"{sha}","ref":"main","status":"{status}","updated_at":"{updated}"}}"#)
}

pub(super) fn server() -> TestServer {
    TestServer::with_routes(&[
        ("/api/v4/user", r#"{"id":1,"username":"sam","name":"Sam"}"#),
        (PROJECT_PATH, PROJECT),
        ("/api/v4/projects/7", PROJECT),
        (MRS, &format!("[{MR_5}]")),
        (PIPELINES, &format!("[{}]", pipeline(1, "aaa", "success", "2026-01-01T00:00:00Z"))),
        (ISSUES, r#"[{"iid":3,"title":"Crash","state":"opened"}]"#),
    ])
}

/// Polls until every GitLab request that was started has been handled.
pub(super) fn settle(app: &Ui, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while app.update(cx, |app, _| {
        app.poll();
        app.has_pending_gitlab_work()
    }) {
        assert!(std::time::Instant::now() < deadline, "GitLab work did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Opens a repository whose `origin` is on the stand-in server, not connected yet.
fn open_with_remote(server: &TestServer, cx: &mut TestAppContext) -> (Fixture, Ui) {
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.git(&["remote", "add", "origin", &format!("{}/group/app.git", server.url)]);
    let app = repo.open(cx);
    app.update(cx, |app, _| app.session.preferences.gitlab.server_url = server.url.clone());
    (repo, app)
}

fn connected(server: &TestServer, cx: &mut TestAppContext) -> (Fixture, Ui) {
    let (repo, app) = open_with_remote(server, cx);
    gitlab::save_token_keychain(GitHost::GitLab, &server.url, TOKEN).unwrap();
    app.update(cx, |app, _| {
        app.session.preferences.gitlab.enabled = true;
        app.detect_gitlab_project(true);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(matches!(app.gitlab_repo_state, gitlab::GitLabRepoState::Connected { .. }), "{}", app.notice);
    });
    (repo, app)
}

#[test]
fn testing_then_saving_a_token_connects_and_loads_the_project() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = open_with_remote(&server, cx);
    app.update(cx, |app, cx| {
        app.gitlab_account.token_input = format!("  {TOKEN}\n");
        app.test_host_connection(GitHost::GitLab, cx);
        assert!(app.gitlab_account.testing);
    });
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert!(!app.gitlab_account.testing);
        let (ok, message) = app.gitlab_account.test_status.clone().unwrap();
        assert!(ok && message.contains("Sam (@sam)") && message.contains("click Save"), "{message}");
        assert!(app.session.preferences.gitlab.connected_username.is_none(), "a test alone must not connect");
        assert!(!app.session.preferences.gitlab.enabled);
    });
    assert_eq!(gitlab::load_token_keychain(GitHost::GitLab, &server.url).unwrap(), None, "a test alone must not save");

    app.update(cx, |app, _| app.save_host_token(GitHost::GitLab));
    settle(&app, cx);
    assert_eq!(gitlab::load_token_keychain(GitHost::GitLab, &server.url).unwrap().as_deref(), Some(TOKEN));
    app.read_with(cx, |app, _| {
        assert!(app.gitlab_account.token_input.is_empty());
        assert!(app.gitlab_account.has_saved_token && app.has_associated_gitlab_repo());
        assert_eq!(app.session.preferences.gitlab.connected_username.as_deref(), Some("sam"));
        assert_eq!(app.notice, "GitLab refreshed · 1 MRs · 1 pipelines · 1 issues");
        assert!(app.gitlab_refresh_progress.is_none());
        assert!(!app.toasts.iter().any(|toast| toast.variant == ToastVariant::Loading));
        assert!(!serde_json::to_string(&app.session).unwrap().contains(TOKEN), "the token must not reach session.json");
    });
    for request in server.requests() {
        assert!(request.starts_with("GET "), "only reads are allowed: {request}");
        assert!(request.contains(&format!("PRIVATE-TOKEN: {TOKEN}\r\n")));
        assert!(!request.lines().next().unwrap().contains(TOKEN));
    }

    // With a saved token, an empty box tests and re-saves the saved one.
    app.update(cx, |app, cx| app.test_host_connection(GitHost::GitLab, cx));
    cx.run_until_parked();
    app.update(cx, |app, _| {
        assert!(app.gitlab_account.test_status.as_ref().unwrap().1.starts_with("Connected (read-only)"));
        app.save_host_token(GitHost::GitLab);
        assert_eq!(app.notice.split('…').next().unwrap(), "Refreshing GitLab project group/app");
    });
    settle(&app, cx);
    assert_eq!(gitlab::load_token_keychain(GitHost::GitLab, &server.url).unwrap().as_deref(), Some(TOKEN));
}

#[test]
fn bad_gitlab_settings_are_refused_without_a_request() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = open_with_remote(&server, cx);
    app.update(cx, |app, cx| {
        app.save_host_token(GitHost::GitLab);
        assert!(app.error && app.notice.contains("Enter a GitLab Personal Access Token"), "{}", app.notice);
        app.test_host_connection(GitHost::GitLab, cx);
        assert!(app.error && !app.gitlab_account.testing);
        app.gitlab_account.token_input = TOKEN.into();
        app.session.preferences.gitlab.server_url = "https://bad host".into();
        app.save_host_token(GitHost::GitLab);
        assert!(app.error && app.notice.contains("valid GitLab server URL"), "{}", app.notice);
        app.test_host_connection(GitHost::GitLab, cx);
        assert!(app.error && !app.gitlab_account.testing);
        assert!(!app.session.preferences.gitlab.enabled);
        assert_eq!(app.gitlab_account.token_input, TOKEN, "a refused token stays in the box");
    });
    assert!(server.requests().is_empty());

    server.route("/api/v4/user", 401, "");
    app.update(cx, |app, cx| {
        app.session.preferences.gitlab.server_url = server.url.clone();
        app.test_host_connection(GitHost::GitLab, cx);
    });
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        assert!(app.error && app.notice.contains("401"), "{}", app.notice);
        assert!(app.gitlab_account.last_tested_user.is_none());
    });
}

#[test]
fn disconnecting_removes_the_token_and_ignores_late_replies() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        app.open_gitlab_mr(mr(5));
        app.fetch_gitlab_merge_requests();
        app.fetch_gitlab_issues();
        app.clear_host_token(GitHost::GitLab);
        assert!(!app.has_pending_gitlab_work(), "replies still on their way must be dropped");
    });
    settle(&app, cx);
    assert_eq!(gitlab::load_token_keychain(GitHost::GitLab, &server.url).unwrap(), None);
    let before = server.requests().len();
    app.update(cx, |app, _| {
        assert!(app.gitlab_mrs.is_empty() && app.gitlab_issues.is_empty());
        assert!(app.gitlab_pipelines_by_sha.is_empty() && app.gitlab_mr_viewer.is_none());
        assert!(!app.gitlab_mrs_loading && !app.gitlab_issues_loading && !app.gitlab_account.has_saved_token);
        assert!(!app.session.preferences.gitlab.enabled);
        assert!(app.session.preferences.gitlab.connected_username.is_none());
        app.detect_gitlab_project(true);
        assert_eq!(app.gitlab_repo_state, gitlab::GitLabRepoState::NotConfigured);
        app.fetch_gitlab_pipelines();
        assert!(!app.poll_gitlab_timers());
    });
    assert_eq!(server.requests().len(), before);
}

#[test]
fn project_is_cached_and_failures_clear_old_data() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (repo, app) = connected(&server, cx);
    app.update(cx, |app, _| app.detect_gitlab_project(false));
    settle(&app, cx);
    assert_eq!(server.hits(PROJECT_PATH), 1, "a recent project comes from the cache");
    app.read_with(cx, |app, _| assert_eq!(app.gitlab_mrs.len(), 1));

    // One failing list keeps the others and names the problem.
    server.route(MRS, 500, "broken");
    app.update(cx, |app, _| app.detect_gitlab_project(true));
    settle(&app, cx);
    assert_eq!(server.hits(PROJECT_PATH), 2);
    app.read_with(cx, |app, _| {
        assert!(app.gitlab_mrs_error.as_ref().unwrap().contains("HTTP 500: broken"));
        assert_eq!(app.gitlab_issues.len(), 1);
        assert!(app.notice.contains("HTTP 500"), "{}", app.notice);
        assert!(app.gitlab_refresh_progress.is_none());
    });

    server.route(PROJECT_PATH, 404, "");
    app.update(cx, |app, _| app.detect_gitlab_project(true));
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(matches!(app.gitlab_repo_state, gitlab::GitLabRepoState::Error { .. }));
        assert!(app.error && app.notice.contains("404"), "{}", app.notice);
        assert!(app.gitlab_issues.is_empty() && app.gitlab_pipelines_by_sha.is_empty());
        assert!(!app.toasts.iter().any(|toast| toast.variant == ToastVariant::Loading));
    });

    repo.git(&["remote", "set-url", "origin", "https://elsewhere.example/group/app.git"]);
    super::state_tests::refresh(&app, cx);
    app.update(cx, |app, _| {
        app.detect_gitlab_project(true);
        assert_eq!(app.gitlab_repo_state, gitlab::GitLabRepoState::NoMatchingRemote);
        assert!(!app.has_associated_gitlab_repo());
    });
}

#[test]
fn replies_for_another_repository_are_ignored() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        let elsewhere = "/another/repository".to_string();
        let (tx, rx) = mpsc::channel();
        tx.send((elsewhere.clone(), Ok(Listing::new(vec![mr(99)], false)))).unwrap();
        app.gitlab_mrs_bg_rx = Some(rx);
        let (tx, rx) = mpsc::channel();
        let other = serde_json::from_str(&pipeline(9, "zzz", "failed", "")).unwrap();
        tx.send((elsewhere.clone(), Ok(Listing::new(vec![other], false)), None)).unwrap();
        app.gitlab_pipelines_bg_rx = Some(rx);
        let (tx, rx) = mpsc::channel();
        tx.send((elsewhere, "opened", Ok(Listing::default()))).unwrap();
        app.gitlab_issues_bg_rx = Some(rx);
        app.poll();
        assert_eq!(app.gitlab_mrs[0].iid, 5);
        assert!(!app.gitlab_pipelines_by_sha.contains_key("zzz"));
        assert_eq!(app.gitlab_issues.len(), 1);
    });

    let other = Fixture::new();
    commit_file(&other.root, "b.txt", "one\n", "one");
    app.update(cx, |app, _| app.open(other.root.clone()));
    finish_task(&app, cx);
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.repo.root, other.root);
        assert_eq!(app.gitlab_repo_state, gitlab::GitLabRepoState::NoMatchingRemote);
        assert!(app.gitlab_mrs.is_empty() && app.gitlab_pipelines_by_sha.is_empty());
    });
}

#[test]
fn pipeline_updates_reach_the_open_viewer() {
    let server = server();
    let jobs = "/api/v4/projects/7/pipelines/2/jobs";
    let list = |status: &str, updated: &str| {
        format!("[{},{}]", pipeline(1, "aaa", "success", "2026-01-01T00:00:00Z"), pipeline(2, "aaa", status, updated))
    };
    server.route(PIPELINES, 200, &list("running", "2026-01-02T00:00:00Z"));
    server.route(jobs, 200, r#"[{"id":10,"name":"build","status":"success"},{"id":11,"name":"test","status":"running"}]"#);
    server.route("/api/v4/projects/7/jobs/11/trace", 200, "running tests\n");
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        assert_eq!(app.gitlab_pipelines_by_sha["aaa"].iter().map(|p| p.id).collect::<Vec<_>>(), [2, 1]);
        assert!(app.has_active_gitlab_pipelines());
        app.open_gitlab_pipeline(app.gitlab_pipelines_by_sha["aaa"][0].clone());
        assert!(app.doc_tab_is_open(DocTab::GitLabPipeline));
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        let viewer = app.gitlab_pipeline_viewer.as_ref().unwrap();
        assert!(!viewer.loading_jobs && !viewer.final_jobs_loaded);
        let job = viewer.jobs[1].clone();
        app.select_gitlab_job(job);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        let viewer = app.gitlab_pipeline_viewer.as_ref().unwrap();
        assert_eq!(viewer.log_lines.as_deref().unwrap(), ["running tests"]);
    });

    // The pipeline finishes. A stale job list must not turn a finished job back to running.
    server.route(PIPELINES, 200, &list("success", "2026-01-03T00:00:00Z"));
    server.route(jobs, 200, r#"[{"id":10,"name":"build","status":"running"},{"id":11,"name":"test","status":"success"}]"#);
    app.update(cx, |app, _| app.fetch_gitlab_pipelines());
    settle(&app, cx);
    assert_eq!(server.hits(jobs), 2, "a status change reloads the jobs");
    app.update(cx, |app, _| {
        assert!(!app.has_active_gitlab_pipelines());
        assert_eq!(app.gitlab_pipelines_by_sha["aaa"].len(), 2, "updates replace, not duplicate");
        let viewer = app.gitlab_pipeline_viewer.as_ref().unwrap();
        assert_eq!(viewer.jobs.iter().map(|job| job.status.as_str()).collect::<Vec<_>>(), ["success", "success"]);
        assert_eq!(viewer.selected_job.as_ref().unwrap().status, "success");
        assert!(viewer.final_jobs_loaded);
        app.fetch_open_gitlab_pipeline_jobs();
        assert!(app.gitlab_pipeline_jobs_rx.is_none(), "final jobs are not asked for again");
        app.fetch_gitlab_pipelines();
    });
    settle(&app, cx);
    let updates: Vec<bool> = server
        .requests()
        .iter()
        .filter(|request| request.starts_with(&format!("GET {PIPELINES}?")))
        .map(|request| request.contains("updated_after="))
        .collect();
    assert_eq!(updates, [false, false, true], "only finished pipelines allow a partial update");

    server.route("/api/v4/projects/7/jobs/10/trace", 403, "");
    app.update(cx, |app, _| {
        let job = app.gitlab_pipeline_viewer.as_ref().unwrap().jobs[0].clone();
        app.select_gitlab_job(job);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        let viewer = app.gitlab_pipeline_viewer.as_ref().unwrap();
        assert!(viewer.log_lines.is_none() && !viewer.loading_log);
        assert!(viewer.log_error.as_ref().unwrap().contains("403"));
    });
}

#[test]
fn merge_request_viewer_loads_details_and_changes_once() {
    let server = server();
    let detail = format!("{MRS}/5");
    let changes = format!("{MRS}/5/changes");
    server.route(&detail, 200, &MR_5.replace("Add search", "Add faster search"));
    server.route(&format!("{detail}/discussions"), 200, r#"[{"id":"d","notes":[{"id":1,"body":"Nice"}]}]"#);
    server.route(&changes, 200, r#"{"changes":[{"old_path":"a.txt","new_path":"a.txt","diff":"@@ -1 +1 @@\n-a\n+b\n"}]}"#);
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        app.open_gitlab_mr(mr(5));
        app.show_gitlab_mr_changes();
        app.show_gitlab_mr_changes();
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        let viewer = app.gitlab_mr_viewer.as_ref().unwrap();
        assert!(!viewer.loading && viewer.error.is_none());
        assert_eq!(viewer.mr.title, "Add faster search");
        assert_eq!(viewer.detail.as_ref().unwrap().notes[0].body, "Nice");
        assert_eq!(viewer.changes.as_ref().unwrap()[0].new_path, "a.txt");
        app.show_gitlab_mr_changes();
    });
    assert_eq!(server.hits(&changes), 1);

    // The reply for !5 arrives after the user has opened !6.
    app.update(cx, |app, _| {
        app.open_gitlab_mr(mr(5));
        let late = app.gitlab_mr_detail_rx.take();
        app.open_gitlab_mr(mr(6));
        app.gitlab_mr_detail_rx = late;
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        let viewer = app.gitlab_mr_viewer.as_ref().unwrap();
        assert_eq!(viewer.mr.iid, 6);
        assert!(viewer.detail.is_none());
        app.open_gitlab_mr(mr(6));
        app.show_gitlab_mr_changes();
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        let viewer = app.gitlab_mr_viewer.as_ref().unwrap();
        assert!(viewer.error.as_ref().unwrap().contains("404") && !viewer.loading);
        assert!(viewer.changes_error.as_ref().unwrap().contains("404"));

        gitlab::delete_token_keychain(GitHost::GitLab, &server.url).unwrap();
        app.open_gitlab_mr(mr(5));
        app.show_gitlab_mr_changes();
        let viewer = app.gitlab_mr_viewer.as_ref().unwrap();
        assert!(!viewer.loading && viewer.error.as_ref().unwrap().contains("Connect your GitLab account"));
        assert!(viewer.changes_error.as_ref().unwrap().contains("Connect your GitLab account"));
    });
}

#[test]
fn issues_follow_the_filter_and_open_with_notes() {
    let server = server();
    server.route(&format!("{ISSUES}?state=closed"), 200, r#"[{"iid":2,"title":"Old","state":"closed"}]"#);
    server.route(&format!("{ISSUES}/2"), 200, r#"{"iid":2,"title":"Old","state":"closed","description":"Fixed"}"#);
    server.route(&format!("{ISSUES}/2/notes"), 200, r#"[{"id":1,"body":"Done"}]"#);
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        assert_eq!(app.gitlab_issues[0].iid, 3);
        // A reply for the old filter must not fill the new list.
        app.fetch_gitlab_issues();
        app.gitlab_issues_filter = "Closed";
        app.gitlab_issues.clear();
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert!(app.gitlab_issues.is_empty());
        app.fetch_gitlab_issues();
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert_eq!(app.gitlab_issues[0].iid, 2);
        app.open_gitlab_issue(app.gitlab_issues[0].clone());
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        let viewer = app.gitlab_issue_viewer.as_ref().unwrap();
        assert!(!viewer.loading);
        assert_eq!(viewer.issue.description.as_deref(), Some("Fixed"));
        assert_eq!(viewer.detail.as_ref().unwrap().notes.len(), 1);
        let mut missing = viewer.issue.clone();
        missing.iid = 404;
        app.open_gitlab_issue(missing);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(app.gitlab_issue_viewer.as_ref().unwrap().error.as_ref().unwrap().contains("404"));
    });
}

#[test]
fn timers_ask_only_for_what_is_due() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    let counts = || [PIPELINES, MRS, ISSUES].map(|path| server.hits(path));
    let start = counts();
    app.update(cx, |app, _| {
        assert!(!app.poll_gitlab_timers(), "everything was just loaded");
        let old = std::time::Instant::now() - Duration::from_secs(40);
        app.gitlab_last_pipeline_poll = old;
        app.gitlab_last_mr_poll = old;
        app.gitlab_last_issue_poll = old;
        assert!(app.poll_gitlab_timers());
    });
    settle(&app, cx);
    assert_eq!(counts(), [start[0] + 1, start[1], start[2]], "merge requests and issues are manual by default");

    app.update(cx, |app, _| {
        let cfg = &mut app.session.preferences.gitlab;
        (cfg.pipeline_poll_secs, cfg.pipeline_poll_configured) = (0, true);
        (cfg.mr_poll_secs, cfg.issue_poll_secs) = (30, 30);
        app.gitlab_last_pipeline_poll = std::time::Instant::now() - Duration::from_secs(40);
        assert!(app.poll_gitlab_timers());
    });
    settle(&app, cx);
    assert_eq!(counts(), [start[0] + 1, start[1] + 1, start[2] + 1], "pipeline checks can be turned off");
}

#[test]
fn a_push_checks_for_its_new_pipeline() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (repo, app) = connected(&server, cx);
    let bare = tempfile::tempdir().unwrap();
    let path = bare.path().to_str().unwrap();
    git::run(path, &["init", "--bare", "-b", "main"]).unwrap();
    repo.git(&["remote", "set-url", "--push", "origin", path]);
    let before = server.hits(PIPELINES);
    app.update(cx, |app, _| {
        app.action("Push", &["push", "--set-upstream", "--", "origin", "refs/heads/main:refs/heads/main"]);
    });
    finish_task(&app, cx);
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert!(!app.error, "{}", app.notice);
        assert_eq!(app.gitlab_push_pipeline_checks.len(), 3);
        assert!(app.poll_gitlab_timers(), "the first check is due at once");
        assert_eq!(app.gitlab_push_pipeline_checks.len(), 2);
    });
    settle(&app, cx);
    assert!(server.hits(PIPELINES) > before);
}

#[test]
fn browsing_projects_sends_the_search_and_reports_errors() {
    let server = server();
    server.route("/api/v4/projects", 200, &format!("[{PROJECT}]"));
    let cx = &mut TestAppContext::single();
    let (_repo, app) = open_with_remote(&server, cx);
    app.update(cx, |app, _| {
        app.fetch_browse_projects(GitHost::GitLab, &app.repo_search.clone());
        assert!(app.gitlab_account.browse_error.as_ref().unwrap().contains("Connect your GitLab account"));
        assert!(!app.gitlab_account.browse_loading);
        gitlab::save_token_keychain(GitHost::GitLab, &server.url, TOKEN).unwrap();
        app.repo_search = " my app ".into();
        app.fetch_browse_projects(GitHost::GitLab, &app.repo_search.clone());
        assert!(app.gitlab_account.browse_loading);
    });
    settle(&app, cx);
    assert!(server.requests()[0].contains("&search=my%20app&"));
    server.route("/api/v4/projects", 403, "");
    app.update(cx, |app, _| {
        assert_eq!(app.gitlab_account.browse_projects[0].path_with_namespace, "group/app");
        assert!(app.gitlab_account.browse_error.is_none() && !app.gitlab_account.browse_loading);
        app.fetch_browse_projects(GitHost::GitLab, &app.repo_search.clone());
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| assert!(app.gitlab_account.browse_error.as_ref().unwrap().contains("403")));
}

#[test]
fn launchpad_loads_once_and_caches_discussions() {
    let server = server();
    server.route(LAUNCHPAD_MRS, 200, &format!("[{MR_5}]"));
    server.route("/api/v4/issues", 200, "[]");
    let discussions = format!("{MRS}/5/discussions");
    server.route(&discussions, 200, r#"[{"id":"d1","notes":[{"id":1,"body":"Why?"}]}]"#);
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| app.show_launchpad());
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert_eq!(app.tab, "Launchpad");
        let data = app.launchpad_data.as_ref().unwrap();
        assert_eq!(data.merge_requests.len(), 1, "the same merge request from several lists is shown once");
        assert_eq!(app.session.preferences.gitlab.connected_username.as_deref(), Some("sam"));
        app.show_launchpad();
        assert!(app.launchpad_rx.is_none(), "loaded data is reused");
        app.select_launchpad_mr(mr(5));
        app.select_launchpad_mr(mr(5));
    });
    settle(&app, cx);
    app.update(cx, |app, _| app.select_launchpad_mr(mr(5)));
    settle(&app, cx);
    assert_eq!(server.hits(&discussions), 1);
    let key = mr(5).launchpad_key();
    app.update(cx, |app, _| {
        assert_eq!(app.launchpad_mr_discussions[&key].len(), 1);
        assert!(app.launchpad_mr_discussions_loading.is_none());
        app.select_launchpad_mr(mr(6));
        for list in [App::toggle_launchpad_pin, App::toggle_launchpad_snooze] {
            list(app, key.clone());
        }
        assert_eq!((&app.session.launchpad_pinned, &app.session.launchpad_snoozed), (&vec![key.clone()], &vec![key.clone()]));
        for list in [App::toggle_launchpad_pin, App::toggle_launchpad_snooze] {
            list(app, key.clone());
        }
        assert!(app.session.launchpad_pinned.is_empty() && app.session.launchpad_snoozed.is_empty());
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        let (key, error) = app.launchpad_mr_discussions_error.as_ref().unwrap();
        assert!(key == &mr(6).launchpad_key() && error.contains("404"));
    });

    // A failed refresh keeps what was already loaded.
    server.route(LAUNCHPAD_MRS, 500, "");
    server.route("/api/v4/issues", 500, "");
    app.update(cx, |app, _| app.refresh_workspace());
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(app.launchpad_error.as_ref().unwrap().contains("500"));
        assert!(app.launchpad_data.is_some() && !app.launchpad_loading);
    });
}

#[test]
fn launchpad_clone_upgrades_only_an_untouched_url() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    for edit in [false, true] {
        app.update(cx, |app, _| {
            app.clone_launchpad_mr_repo(&mr(5));
            let dialog = app.dialog.as_mut().unwrap();
            assert_eq!(dialog.clone_branch.as_deref(), Some("search"));
            if edit {
                dialog.value = "https://typed.example/x.git".into();
            }
        });
        settle(&app, cx);
        app.read_with(cx, |app, _| {
            let expected = if edit { "https://typed.example/x.git" } else { "git@host:group/app.git" };
            assert_eq!(app.dialog.as_ref().unwrap().value, expected);
        });
    }
}

#[test]
fn turning_gitlab_off_clears_launchpad_and_turning_it_on_loads_it_again() {
    let server = server();
    server.route(LAUNCHPAD_MRS, 200, &format!("[{MR_5}]"));
    server.route("/api/v4/issues", 200, "[]");
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| app.show_launchpad());
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert_eq!(app.launchpad_open_count(), 1);
        app.select_launchpad_mr(mr(5));
        app.fetch_launchpad(true);
        app.toggle_host(GitHost::GitLab);
        assert!(app.launchpad_data.is_none() && app.launchpad_selected_mr.is_none() && !app.launchpad_loading);
        assert!(!app.has_pending_gitlab_work(), "a late reply must not bring it back");
    });
    let sent = server.requests().len();
    app.update(cx, |app, _| {
        app.fetch_launchpad(true);
        app.show_launchpad();
        assert!(app.launchpad_rx.is_none(), "Refresh Data loads nothing while GitLab is off");
    });
    settle(&app, cx);
    assert_eq!(server.requests().len(), sent);
    app.update(cx, |app, _| app.toggle_host(GitHost::GitLab));
    settle(&app, cx);
    app.read_with(cx, |app, _| assert_eq!(app.launchpad_open_count(), 1));
}

#[test]
fn disconnecting_also_clears_launchpad() {
    let server = server();
    server.route(LAUNCHPAD_MRS, 200, &format!("[{MR_5}]"));
    server.route("/api/v4/issues", 200, "[]");
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| app.show_launchpad());
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert!(app.launchpad_data.is_some());
        app.select_launchpad_mr(mr(5));
        app.fetch_launchpad(true);
        app.clear_host_token(GitHost::GitLab);
        assert!(app.launchpad_selected_mr.is_none() && !app.launchpad_loading);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(app.launchpad_data.is_none(), "private data must not stay on screen");
        assert!(app.session.preferences.gitlab.connected_username.is_none());
    });
}

#[test]
fn switching_servers_reloads_launchpad() {
    let (old, new) = (server(), server());
    old.route(LAUNCHPAD_MRS, 200, &format!("[{MR_5}]"));
    new.route(LAUNCHPAD_MRS, 200, "[]");
    new.route("/api/v4/user", 200, r#"{"id":2,"username":"alex"}"#);
    for server in [&old, &new] {
        server.route("/api/v4/issues", 200, "[]");
    }
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&old, cx);
    app.update(cx, |app, _| app.show_launchpad());
    settle(&app, cx);
    app.update(cx, |app, _| {
        app.session.preferences.gitlab.server_url = new.url.clone();
        app.gitlab_account.token_input = TOKEN.into();
        // Launchpad is still the open tab behind the settings, so it reloads by itself.
        app.save_host_token(GitHost::GitLab);
        assert!(app.launchpad_data.is_none() && app.launchpad_loading);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(app.launchpad_data.as_ref().unwrap().merge_requests.is_empty(), "still shows the old server");
        assert_eq!(app.session.preferences.gitlab.connected_username.as_deref(), Some("alex"));
    });
    assert!(new.requests().iter().any(|request| request.contains("reviewer_username=alex")));
    assert!(!new.requests().iter().any(|request| request.contains("reviewer_username=sam")));
}

#[test]
fn a_request_that_dies_does_not_leave_the_refresh_running() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        app.start_gitlab_refresh_toast("Checking…");
        // Dropping the other end is what a crashed request does.
        app.gitlab_mrs_bg_rx = Some(mpsc::channel().1);
        app.gitlab_pipelines_bg_rx = Some(mpsc::channel().1);
        app.gitlab_issues_bg_rx = Some(mpsc::channel().1);
        (app.gitlab_mrs_loading, app.gitlab_issues_loading) = (true, true);
        app.poll();
        assert!(app.gitlab_refresh_progress.is_none() && !app.gitlab_mrs_loading && !app.gitlab_issues_loading);
        assert!(app.notice.contains("stopped unexpectedly"), "{}", app.notice);
        let toast = app.toasts.last().unwrap();
        assert_eq!((toast.variant, toast.title.as_str()), (ToastVariant::Warning, "GitLab Partly Refreshed"));
        assert!(app.gitlab_mrs_error.is_some() && app.gitlab_issues_error.is_some());

        app.detect_gitlab_project(true);
        app.gitlab_bg_rx = Some(mpsc::channel().1);
        app.poll();
        assert!(matches!(app.gitlab_repo_state, gitlab::GitLabRepoState::Error { .. }));
        assert!(app.gitlab_refresh_progress.is_none());
    });
}

#[test]
fn replies_from_the_other_service_do_not_fill_the_open_tab() {
    let server = server();
    server.route(&format!("{MRS}/5"), 200, MR_5);
    server.route(&format!("{MRS}/5/discussions"), 200, "[]");
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        app.open_gitlab_mr(mr(5));
        let (tx, rx) = mpsc::channel();
        app.gitlab_mr_detail_rx = Some(rx);
        // The same numbers, on GitHub.
        let project = app.gitlab_mr_viewer.as_ref().unwrap().project.clone();
        tx.send(((GitHost::GitHub, project), 5, Err("wrong".into()))).unwrap();
        app.poll();
        let viewer = app.gitlab_mr_viewer.as_ref().unwrap();
        assert!(viewer.loading && viewer.error.is_none());

        let project = viewer.project.clone();
        app.open_gitlab_issue(app.gitlab_issues[0].clone());
        app.open_gitlab_pipeline(app.gitlab_pipelines_by_sha["aaa"][0].clone());
        app.gitlab_pipeline_viewer.as_mut().unwrap().selected_job =
            serde_json::from_str(r#"{"id":10,"name":"build","status":"running"}"#).unwrap();
        app.gitlab_pipeline_viewer.as_mut().unwrap().loading_log = true;
        let github = || (GitHost::GitHub, project.clone());
        let (tx, rx) = mpsc::channel();
        tx.send((github(), 3, Err("wrong".into()))).unwrap();
        app.gitlab_issue_detail_rx = Some(rx);
        let (tx, rx) = mpsc::channel();
        tx.send((github(), 1, false, Err("wrong".into()))).unwrap();
        app.gitlab_pipeline_jobs_rx = Some(rx);
        let (tx, rx) = mpsc::channel();
        tx.send((github(), 10, Err("wrong".into()))).unwrap();
        app.gitlab_job_log_rx = Some(rx);
        app.poll();
        assert!(app.gitlab_issue_detail_rx.is_none() && app.gitlab_pipeline_jobs_rx.is_none() && app.gitlab_job_log_rx.is_none());
        let (issue, pipeline) = (app.gitlab_issue_viewer.as_ref().unwrap(), app.gitlab_pipeline_viewer.as_ref().unwrap());
        assert!(issue.loading && issue.error.is_none());
        assert!(pipeline.loading_jobs && pipeline.jobs_error.is_none());
        assert!(pipeline.loading_log && pipeline.log_error.is_none());

        // Without a project there is nothing to ask for.
        let before = server.requests().len();
        let nowhere = git_host::ProjectRef { id: 0, path: String::new() };
        app.open_gitlab_mr_in_project(nowhere.clone(), mr(5));
        app.open_gitlab_issue_in_project(nowhere, gitlab::parse_issue_json(r#"{"iid":3,"title":"Crash"}"#).unwrap());
        assert!(app.gitlab_mr_detail_rx.is_none() && app.gitlab_issue_detail_rx.is_none());
        let (mr, issue) = (app.gitlab_mr_viewer.as_ref().unwrap(), app.gitlab_issue_viewer.as_ref().unwrap());
        assert!(!mr.loading && mr.error.as_ref().unwrap().contains("which project this merge request is in"));
        assert!(!issue.loading && issue.error.as_ref().unwrap().contains("which project this issue is in"));
        assert_eq!(server.requests().len(), before);
    });
}

#[test]
fn saving_without_a_test_still_finds_out_who_you_are() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = open_with_remote(&server, cx);
    app.update(cx, |app, _| {
        app.gitlab_account.token_input = TOKEN.into();
        app.session.preferences.gitlab.connected_username = Some("someone-else".into());
        app.save_host_token(GitHost::GitLab);
        assert!(app.session.preferences.gitlab.connected_username.is_none());
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        let config = &mut app.session.preferences.gitlab;
        assert_eq!((config.connected_username.as_deref(), config.connected_name.as_deref()), (Some("sam"), Some("Sam")));
        // A name that is still missing is looked up with the next refresh.
        config.connected_username = None;
        app.fetch_gitlab_merge_requests();
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert_eq!(app.session.preferences.gitlab.connected_username.as_deref(), Some("sam"));
        // Another port is another server, so its first save needs a token.
        app.session.preferences.gitlab.server_url = "http://127.0.0.1:1".into();
        app.save_host_token(GitHost::GitLab);
        assert!(app.error && app.notice.contains("Enter a GitLab Personal Access Token first"), "{}", app.notice);
    });
}

#[test]
fn a_waiting_manual_pipeline_is_not_active() {
    let server = server();
    server.route(PIPELINES, 200, &format!("[{}]", pipeline(1, "aaa", "manual", "2026-01-01T00:00:00Z")));
    server.route("/api/v4/projects/7/pipelines/1/jobs", 200, r#"[{"id":10,"name":"deploy","status":"manual"}]"#);
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        assert!(!app.has_active_gitlab_pipelines());
        app.open_gitlab_pipeline(app.gitlab_pipelines_by_sha["aaa"][0].clone());
    });
    settle(&app, cx);
    // Someone starts the job.
    server.route(PIPELINES, 200, &format!("[{}]", pipeline(1, "aaa", "running", "2026-01-02T00:00:00Z")));
    server.route("/api/v4/projects/7/pipelines/1/jobs", 200, r#"[{"id":10,"name":"deploy","status":"running"}]"#);
    app.update(cx, |app, _| {
        assert!(app.gitlab_pipeline_viewer.as_ref().unwrap().final_jobs_loaded);
        app.fetch_gitlab_pipelines();
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        let viewer = app.gitlab_pipeline_viewer.as_ref().unwrap();
        assert_eq!((viewer.pipeline.status.as_str(), viewer.jobs[0].status.as_str()), ("running", "running"));
        assert!(app.has_active_gitlab_pipelines() && !viewer.final_jobs_loaded);
    });
}

#[test]
fn choosing_another_request_in_launchpad_ends_the_wait_for_the_first() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        app.launchpad_mr_discussions.insert(mr(6).launchpad_key(), Vec::new());
        let mut nowhere = mr(8);
        nowhere.project_id = 0;
        for next in [mr(6), nowhere] {
            app.select_launchpad_mr(mr(5));
            assert!(app.launchpad_mr_discussions_loading.is_some());
            app.select_launchpad_mr(next);
            assert!(app.launchpad_mr_discussions_loading.is_none() && app.launchpad_mr_discussions_rx.is_none());
        }
        let mut fork = mr(5);
        fork.from_fork = true;
        app.clone_launchpad_mr_repo(&fork);
        assert_eq!(app.dialog.as_ref().unwrap().clone_branch, None, "the branch is in the fork");
    });
}

#[test]
fn a_gap_between_refreshes_starts_the_pipeline_list_again() {
    let list = |ids: std::ops::RangeInclusive<u64>, day: &str| {
        let all: Vec<_> = ids.rev().map(|id| pipeline(id, &format!("sha{id}"), "success", &format!("2026-01-{day}T00:00:00Z"))).collect();
        format!("[{}]", all.join(","))
    };
    let server = server();
    server.route(PIPELINES, 200, &format!("[{}]", pipeline(1, "aaa", "running", "2026-01-01T00:00:00Z")));
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    let refresh = |cx: &mut TestAppContext| {
        app.update(cx, |app, _| app.fetch_gitlab_pipelines());
        settle(&app, cx);
    };
    // Few changes: the old one is still what it was.
    server.route(PIPELINES, 200, &list(2..=5, "02"));
    refresh(cx);
    app.read_with(cx, |app, _| assert!(app.gitlab_pipelines_by_sha.len() == 5 && app.has_active_gitlab_pipelines()));
    // A full page of changes: the running one can have finished behind it.
    server.route(PIPELINES, 200, &list(6..=105, "03"));
    refresh(cx);
    app.read_with(cx, |app, _| {
        assert!(!app.gitlab_pipelines_by_sha.contains_key("aaa") && !app.has_active_gitlab_pipelines());
        assert_eq!(app.gitlab_pipelines_by_sha.len(), 100);
    });
    // The same when nothing was running, after the most pages allowed.
    server.route(PIPELINES, 200, &list(106..=205, "04"));
    refresh(cx);
    app.read_with(cx, |app, _| {
        assert!(app.gitlab_pipelines_by_sha.contains_key("sha205") && !app.gitlab_pipelines_by_sha.contains_key("sha6"));
    });
    // A full page that reaches back to what is known leaves no gap.
    let joined = format!("{},{}", list(206..=304, "05").trim_end_matches(']'), &list(205..=205, "04")[1..]);
    server.route(PIPELINES, 200, &joined);
    refresh(cx);
    app.read_with(cx, |app, _| assert_eq!(app.gitlab_pipelines_by_sha.len(), 199));
}

#[test]
fn a_tested_name_is_not_used_for_another_token() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = open_with_remote(&server, cx);
    app.update(cx, |app, cx| {
        app.gitlab_account.token_input = TOKEN.into();
        app.test_host_connection(GitHost::GitLab, cx);
    });
    cx.run_until_parked();
    server.route("/api/v4/user", 200, r#"{"id":2,"username":"alex","name":"Alex"}"#);
    app.update(cx, |app, _| {
        app.gitlab_account.token_input = format!("{TOKEN}-other");
        app.save_host_token(GitHost::GitLab);
        assert_eq!(app.session.preferences.gitlab.connected_username, None);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.session.preferences.gitlab.connected_username.as_deref(), Some("alex"));
    });
}

#[test]
fn the_log_of_a_running_job_grows() {
    let server = server();
    let jobs = "/api/v4/projects/7/pipelines/1/jobs";
    let trace = "/api/v4/projects/7/jobs/10/trace";
    let set = |status: &str, log: &str| {
        server.route(PIPELINES, 200, &format!("[{}]", pipeline(1, "aaa", status, "2026-01-02T00:00:00Z")));
        server.route(jobs, 200, &format!(r#"[{{"id":10,"name":"build","status":"{status}"}}]"#));
        server.route(trace, 200, log);
    };
    set("running", "one\n");
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| app.open_gitlab_pipeline(app.gitlab_pipelines_by_sha["aaa"][0].clone()));
    settle(&app, cx);
    app.update(cx, |app, _| {
        app.select_gitlab_job(app.gitlab_pipeline_viewer.as_ref().unwrap().jobs[0].clone());
        assert!(app.gitlab_pipeline_viewer.as_ref().unwrap().loading_log);
    });
    settle(&app, cx);
    let refresh = |cx: &mut TestAppContext| {
        app.update(cx, |app, _| {
            app.fetch_open_gitlab_pipeline_jobs();
            assert!(!app.gitlab_pipeline_viewer.as_ref().unwrap().loading_log, "the old log stays until the new one is there");
        });
        settle(&app, cx);
    };
    let log = |app: &App| {
        let viewer = app.gitlab_pipeline_viewer.as_ref().unwrap();
        (viewer.log_lines.as_ref().unwrap().join(" "), viewer.log_error.is_some())
    };
    set("running", "one\ntwo\n");
    refresh(cx);
    app.read_with(cx, |app, _| assert_eq!(log(app), ("one two".into(), false)));
    server.route(trace, 500, "");
    refresh(cx);
    app.read_with(cx, |app, _| assert_eq!(log(app), ("one two".into(), false), "it is asked for again soon"));
    // The end of the log has the reason for a failure.
    set("failed", "one\ntwo\nERROR\n");
    refresh(cx);
    app.read_with(cx, |app, _| assert_eq!(log(app).0, "one two ERROR"));
    let asked = server.hits(trace);
    refresh(cx);
    assert_eq!(server.hits(trace), asked, "a finished log does not change");

    // A crashed request must not look like an empty log.
    app.update(cx, |app, _| {
        app.gitlab_job_log_rx = Some(mpsc::channel().1);
        app.gitlab_pipeline_jobs_rx = Some(mpsc::channel().1);
        app.poll();
        let viewer = app.gitlab_pipeline_viewer.as_ref().unwrap();
        assert!(viewer.log_error.is_some() && viewer.jobs_error.is_some());
    });
}

#[test]
fn an_open_pipeline_that_left_the_list_still_finishes() {
    let server = server();
    server.route(PIPELINES, 200, &format!("[{}]", pipeline(1, "aaa", "running", "2026-01-01T00:00:00Z")));
    server.route("/api/v4/projects/7/pipelines/1/jobs", 200, "[]");
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| app.open_gitlab_pipeline(app.gitlab_pipelines_by_sha["aaa"][0].clone()));
    settle(&app, cx);
    let newer: Vec<_> = (2..=101).map(|id| pipeline(id, &format!("sha{id}"), "success", "2026-01-03T00:00:00Z")).collect();
    server.route(PIPELINES, 200, &format!("[{}]", newer.join(",")));
    server.route(&format!("{PIPELINES}/1"), 200, &pipeline(1, "aaa", "failed", "2026-01-02T00:00:00Z"));
    app.update(cx, |app, _| app.fetch_gitlab_pipelines());
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert_eq!(app.gitlab_pipeline_viewer.as_ref().unwrap().pipeline.status, "failed");
        assert!(!app.has_active_gitlab_pipelines());
        app.fetch_gitlab_pipelines();
    });
    settle(&app, cx);
    assert_eq!(server.hits(&format!("{PIPELINES}/1")), 1, "a finished one is not asked for");
}

#[test]
fn an_open_request_can_be_loaded_again() {
    let server = server();
    let detail = format!("{MRS}/5");
    let discussions = format!("{detail}/discussions");
    let changes = format!("{detail}/changes");
    let file = |name: &str| format!(r#"{{"changes":[{{"old_path":"{name}","new_path":"{name}","diff":"@@ -1 +1 @@\n-a\n+b\n"}}]}}"#);
    server.route(&detail, 200, MR_5);
    server.route(&discussions, 200, r#"[{"id":"d","notes":[{"id":1,"body":"Nice"}]}]"#);
    server.route(&changes, 200, &file("a.txt"));
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| app.open_gitlab_mr(mr(5)));
    settle(&app, cx);
    app.update(cx, |app, _| app.refresh_gitlab_mr());
    settle(&app, cx);
    assert_eq!((server.hits(&detail), server.hits(&changes)), (2, 0), "nobody opened the changes yet");
    app.update(cx, |app, _| app.show_gitlab_mr_changes());
    settle(&app, cx);
    app.update(cx, |app, _| {
        app.gitlab_mr_viewer.as_mut().unwrap().shown_rows.insert(0, 900);
        app.refresh_gitlab_mr();
        let viewer = app.gitlab_mr_viewer.as_ref().unwrap();
        assert!(viewer.loading && viewer.changes_rx.is_some());
        assert!(viewer.detail.is_some() && viewer.changes.is_some(), "the old version stays until the new one is there");
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        let viewer = app.gitlab_mr_viewer.as_ref().unwrap();
        assert_eq!(viewer.shown_rows.get(&0), Some(&900), "nothing changed");
    });

    server.route(&detail, 200, &MR_5.replace("Add search", "Add faster search"));
    server.route(&discussions, 200, r#"[{"id":"d","notes":[{"id":1,"body":"Nice"}]},{"id":"e","notes":[{"id":2,"body":"Wait"}]}]"#);
    server.route(&changes, 200, &file("b.txt"));
    app.update(cx, |app, _| app.refresh_gitlab_mr());
    settle(&app, cx);
    let check = |app: &App| {
        let viewer = app.gitlab_mr_viewer.as_ref().unwrap();
        assert!(!viewer.loading && viewer.changes_rx.is_none());
        assert_eq!(viewer.mr.title, "Add faster search");
        assert_eq!(viewer.detail.as_ref().unwrap().discussions.len(), 2);
        assert_eq!(viewer.changes.as_ref().unwrap()[0].new_path, "b.txt");
        assert!(viewer.shown_rows.is_empty(), "the first file is another one now");
        (viewer.error.is_some(), viewer.changes_error.is_some())
    };
    app.read_with(cx, |app, _| assert_eq!(check(app), (false, false)));
    server.route(&detail, 500, "");
    server.route(&changes, 500, "");
    app.update(cx, |app, _| app.refresh_gitlab_mr());
    settle(&app, cx);
    app.read_with(cx, |app, _| assert_eq!(check(app), (true, true), "a failure is shown beside the last version"));
}

#[test]
fn an_open_issue_can_be_loaded_again() {
    let server = server();
    let path = format!("{ISSUES}/3");
    let notes = format!("{path}/notes");
    server.route(&path, 200, r#"{"iid":3,"title":"Crash","state":"opened"}"#);
    server.route(&notes, 200, r#"[{"id":1,"body":"Here too"}]"#);
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| app.open_gitlab_issue(app.gitlab_issues[0].clone()));
    settle(&app, cx);
    server.route(&path, 200, r#"{"iid":3,"title":"Crash","state":"closed"}"#);
    server.route(&notes, 200, r#"[{"id":1,"body":"Here too"},{"id":2,"body":"Fixed"}]"#);
    app.update(cx, |app, _| {
        app.load_gitlab_issue();
        let viewer = app.gitlab_issue_viewer.as_ref().unwrap();
        assert!(viewer.loading && viewer.detail.is_some());
    });
    settle(&app, cx);
    server.route(&path, 500, "");
    for failed in [false, true] {
        app.read_with(cx, |app, _| {
            let viewer = app.gitlab_issue_viewer.as_ref().unwrap();
            assert!(!viewer.loading && !viewer.issue.is_open());
            assert_eq!((viewer.detail.as_ref().unwrap().notes.len(), viewer.error.is_some()), (2, failed));
        });
        app.update(cx, |app, _| app.load_gitlab_issue());
        settle(&app, cx);
    }
}
