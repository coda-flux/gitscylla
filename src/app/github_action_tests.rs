//! Drives the GitHub side of the shared actions against a local stand-in server, which looks
//! like GitHub Enterprise Server. Test builds keep tokens in memory.

use super::gitlab_action_tests::settle;
use super::state_tests::{finish_task, refresh, Fixture};
use crate::git_host::Account;
use crate::test_server::TestServer;
use crate::*;
use git::ops_tests::commit_file;
use gpui::TestAppContext;

type Ui = gpui::Entity<App>;

const TOKEN: &str = "github-token";
const REPO: &str = "/api/v3/repos/team/app";
const REPO_JSON: &str = r#"{"id":9,"name":"app","full_name":"team/app","html_url":"https://github.test/team/app",
    "ssh_url":"git@github.test:team/app.git","clone_url":"https://github.test/team/app.git","default_branch":"main",
    "private":true,"open_issues_count":12,"pushed_at":"2026-05-02T10:00:00Z"}"#;
const GRAPHQL: &str = "/api/graphql";

fn pull(number: u64, more: &str) -> String {
    format!(
        r#"{{"number":{number},"title":"Add search","body":"Finds things","url":"https://github.test/team/app/pull/{number}",
        "state":"OPEN","isDraft":false,"mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","reviewDecision":null,
        "headRefName":"search","baseRefName":"main","headRefOid":"aaa","isCrossRepository":false,
        "updatedAt":"2026-05-02T10:00:00Z","totalCommentsCount":3,"author":{{"login":"kim","name":"Kim"}},
        "assignees":{{"nodes":[{{"login":"sam","name":null}}]}},"reviewRequests":{{"nodes":[{{"requestedReviewer":{{}}}}]}},
        "labels":{{"nodes":[{{"name":"feature"}}]}},"statusCheckRollup":{{"state":"SUCCESS"}},
        "repository":{{"databaseId":9,"nameWithOwner":"team/app"}}{more}}}"#
    )
}

fn issue(number: u64, state: &str, more: &str) -> String {
    format!(
        r#"{{"number":{number},"title":"Crash","body":"It stops","url":"https://github.test/team/app/issues/{number}","state":"{state}",
        "updatedAt":"2026-05-01T10:00:00Z","author":null,"assignees":{{"nodes":[]}},"labels":null,
        "milestone":{{"title":"v2","state":"OPEN"}},"comments":{{"totalCount":1}},
        "repository":{{"databaseId":9,"nameWithOwner":"team/app"}}{more}}}"#
    )
}

fn page(nodes: &str, next: Option<&str>) -> String {
    let cursor = next.map_or("null".to_string(), |next| format!("\"{next}\""));
    format!(r#"{{"nodes":[{nodes}],"pageInfo":{{"hasNextPage":{},"endCursor":{cursor}}}}}"#, next.is_some())
}

/// One answer that holds what every query asks for; the client picks out its own part.
fn graphql(pulls: &str, pull_request: &str) -> String {
    format!(
        r#"{{"data":{{"viewer":{{"login":"sam","name":"Sam"}},
        "toReview":{{"nodes":[{to_review}]}},"created":{{"nodes":[{to_review}]}},"assigned":{{"nodes":[]}},
        "assignedIssues":{{"nodes":[{issue}]}},"createdIssues":{{"nodes":[{issue}]}},
        "repository":{{"pullRequests":{{"nodes":[{pulls}]}},"pullRequest":{pull_request},"issues":{{"nodes":[{issue}]}},"issue":{talk}}}}}}}"#,
        to_review = pull(5, ""),
        issue = issue(3, "OPEN", ""),
        talk = issue(3, "OPEN", &format!(r#","talk":{}"#, page(r#"{"body":"Me too","author":{"login":"lee"},"createdAt":"2026-05-01T11:00:00Z"}"#, None))),
    )
}

fn run(id: u64, name: &str, status: &str, conclusion: &str) -> String {
    format!(
        r#"{{"id":{id},"run_number":{id},"name":"{name}","head_sha":"aaa","head_branch":"search","status":"{status}","conclusion":{conclusion},
        "html_url":"https://github.test/run","created_at":"2026-05-02T10:00:00Z","updated_at":"2026-05-02T10:00:0{id}Z"}}"#
    )
}

fn runs(list: &[String]) -> String {
    format!(r#"{{"total_count":{},"workflow_runs":[{}]}}"#, list.len(), list.join(","))
}

fn server() -> TestServer {
    TestServer::with_routes(&[
        ("/api/v3/user", r#"{"id":1,"login":"sam","name":"Sam","html_url":"https://github.test/sam"}"#),
        (REPO, REPO_JSON),
        (GRAPHQL, &graphql(&pull(5, ""), &pull(5, ""))),
        (&format!("{REPO}/actions/runs"), &runs(&[run(1, "CI", "completed", "\"success\"")])),
    ])
}

fn repository(server: &TestServer, cx: &mut TestAppContext) -> (Fixture, Ui) {
    let repo = Fixture::new();
    commit_file(&repo.root, "a.txt", "one\n", "one");
    repo.git(&["remote", "add", "origin", &format!("{}/team/app.git", server.url)]);
    let app = repo.open(cx);
    app.update(cx, |app, _| app.session.preferences.github.server_url = server.url.clone());
    (repo, app)
}

fn connected(server: &TestServer, cx: &mut TestAppContext) -> (Fixture, Ui) {
    let (repo, app) = repository(server, cx);
    app.update(cx, |app, _| {
        app.github_account.token_input = TOKEN.into();
        app.save_host_token(GitHost::GitHub);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(matches!(app.gitlab_repo_state, gitlab::GitLabRepoState::Connected { .. }), "{}", app.notice);
    });
    (repo, app)
}

fn account(server: &TestServer) -> Account {
    Account { host: GitHost::GitHub, server_url: server.url.clone(), token: TOKEN.into() }
}

fn project() -> git_host::ProjectRef {
    git_host::ProjectRef { id: 9, path: "team/app".into() }
}

#[test]
fn a_saved_token_connects_and_loads_the_repository() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = repository(&server, cx);
    app.update(cx, |app, cx| {
        app.github_account.token_input = format!(" {TOKEN}\n");
        app.test_host_connection(GitHost::GitHub, cx);
    });
    cx.run_until_parked();
    app.update(cx, |app, _| {
        let (ok, message) = app.github_account.test_status.clone().unwrap();
        assert!(ok && message.contains("Sam (@sam)"), "{message}");
        assert!(!app.session.preferences.github.enabled, "a test alone must not connect");
        app.save_host_token(GitHost::GitHub);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.repo_host(), Some(GitHost::GitHub));
        assert_eq!(app.session.preferences.github.connected_username.as_deref(), Some("sam"));
        assert_eq!(app.notice, "GitHub refreshed · 1 PRs · 1 workflow runs · 1 issues");
        let pr = &app.gitlab_mrs[0];
        assert_eq!((pr.number().as_str(), pr.status_label(), pr.project_id), ("#5", "Ready to merge", 9));
        assert_eq!((pr.author.display_name().as_str(), pr.user_notes_count), ("Kim (@kim)", 3));
        assert!(pr.is_assigned_to("sam") && pr.reviewers.is_empty(), "a team is not a person");
        assert_eq!(app.gitlab_pipelines_by_sha["aaa"][0].title(), "CI #1");
        assert_eq!((app.gitlab_issues[0].author.username.as_str(), app.gitlab_issues[0].is_open()), ("ghost", true));
        assert!(!app.session.preferences.gitlab.enabled && !app.gitlab_account.has_saved_token, "GitLab is separate");
        assert!(!serde_json::to_string(&app.session).unwrap().contains(TOKEN));
    });
    for request in server.requests() {
        assert!(request.contains(&format!("Authorization: Bearer {TOKEN}\r\n")), "{request}");
        assert!(!request.lines().next().unwrap().contains(TOKEN));
        if request.starts_with("POST ") {
            assert!(request.starts_with("POST /api/graphql ") && request.contains(r#""query":"query"#), "{request}");
            assert!(!request.contains("mutation"));
        } else {
            assert!(request.starts_with("GET "), "{request}");
        }
    }
}

#[test]
fn refusals_say_what_to_do() {
    let server = server();
    let account = account(&server);
    let user = |status, body: &str| {
        server.route("/api/v3/user", status, body);
        account.user().unwrap_err()
    };
    assert!(user(401, r#"{"message":"Bad credentials"}"#).contains("rejected the token"));
    assert!(user(403, r#"{"message":"API rate limit exceeded for user"}"#).contains("request limit"));
    assert!(user(403, r#"{"message":"Resource protected by organization SAML enforcement."}"#).contains("SAML"));
    assert!(user(404, "").contains("404"));
    assert!(user(502, "<html>").contains("HTTP 502: <html>"));
    assert!(user(200, "[]").contains("Unexpected GitHub response"));

    // GitHub answers a query it refuses with HTTP 200.
    server.route(GRAPHQL, 200, r#"{"data":{"repository":null},"errors":[{"message":"Could not resolve to a Repository"}]}"#);
    assert_eq!(account.merge_requests(&project()).unwrap_err(), "GitHub: Could not resolve to a Repository");
    assert!(account.issue(&project(), 1).unwrap_err().contains("Could not resolve"));
    server.route(GRAPHQL, 200, r#"{"data":null,"errors":[{"message":"Slow down"}]}"#);
    assert_eq!(account.launchpad().unwrap_err(), "GitHub: Slow down");

    // Leaving out one part, here the checks, does not lose the rest.
    let hidden = pull(5, "").replace(r#"{"state":"SUCCESS"}"#, "null");
    let body = graphql(&format!("null,{hidden}"), "null").replacen('{', r#"{"errors":[{"message":"Resource not accessible"}],"#, 1);
    server.route(GRAPHQL, 200, &body);
    let found = account.merge_requests(&project()).unwrap();
    assert!(found.len() == 1 && found[0].head_pipeline.is_none());
}

#[test]
fn pull_request_states_become_one_status() {
    let server = server();
    let account = account(&server);
    let status = |changes: &[(&str, &str)]| {
        let mut body = pull(5, "");
        for (from, to) in changes {
            assert!(body.contains(from), "{from}");
            body = body.replace(from, to);
        }
        server.route(GRAPHQL, 200, &graphql(&body, "null"));
        let pr = account.merge_requests(&project()).unwrap()[0].clone();
        (pr.status_label(), pr.launchpad_bucket("nobody"))
    };
    use gitlab::LaunchpadMrBucket::*;
    let review = r#""reviewDecision":null"#;
    for (changes, expected) in [
        (vec![], ("Ready to merge", ReadyToMerge)),
        (vec![("\"isDraft\":false", "\"isDraft\":true")], ("Draft", Draft)),
        (vec![("\"MERGEABLE\"", "\"CONFLICTING\"")], ("Has conflicts", ResolveConflicts)),
        (vec![("\"SUCCESS\"", "\"FAILURE\"")], ("Checks failed", FailingCi)),
        (vec![("\"SUCCESS\"", "\"PENDING\"")], ("Checks running", WaitingForReview)),
        (vec![(review, r#""reviewDecision":"REVIEW_REQUIRED""#)], ("Needs review", WaitingForReview)),
        (vec![(review, r#""reviewDecision":"CHANGES_REQUESTED""#)], ("Changes requested", Other)),
        (vec![("\"CLEAN\"", "\"BEHIND\"")], ("Branch out of date", Other)),
        (vec![("\"CLEAN\"", "\"BLOCKED\"")], ("Blocked", Other)),
        (vec![("\"CLEAN\"", "\"UNKNOWN\"")], ("Checking…", Other)),
        (vec![("\"OPEN\"", "\"MERGED\"")], ("Merged", Other)),
    ] {
        assert_eq!(status(&changes), expected, "{changes:?}");
    }
}

#[test]
fn a_pull_request_opens_with_every_comment_and_file() {
    let server = server();
    let comment = |body: &str, day: u32| format!(r#"{{"body":"{body}","author":{{"login":"lee"}},"createdAt":"2026-05-0{day}T10:00:00Z"}}"#);
    let reviews = [("Fine", "APPROVED", 4), ("", "CHANGES_REQUESTED", 2), ("", "COMMENTED", 3), ("unsent", "PENDING", 5)]
        .map(|(body, state, day)| comment(body, day).replacen('{', &format!(r#"{{"state":"{state}","#), 1))
        .join(",");
    let thread = |line: &str, side: &str, resolved: bool| {
        format!(
            r#"{{"isResolved":{resolved},"path":"src/a.rs","line":{line},"diffSide":"{side}","comments":{}}}"#,
            page(&[comment("Why?", 3), comment("Because", 4)].join(","), None)
        )
    };
    let threads = [thread("7", "RIGHT", false), thread("2", "LEFT", true), thread("null", "RIGHT", false)].join(",");
    let detail = |comments: String| {
        pull(5, &format!(r#","comments":{comments},"reviews":{},"reviewThreads":{}"#, page(&reviews, None), page(&threads, None)))
    };
    server.route(GRAPHQL, 200, &graphql("", &detail(page(&comment("Hello", 1), None))));
    let files = format!("{REPO}/pulls/5/files");
    server.route(&files, 200, r#"[{"filename":"src/a.rs","status":"modified","patch":"@@ -1 +1 @@\n-a\n+b"},
        {"filename":"new.png","status":"added"},{"filename":"b.rs","previous_filename":"old.rs","status":"renamed"},
        {"filename":"gone.rs","status":"removed","patch":"@@ -1 +0,0 @@\n-x"}]"#);
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        app.open_gitlab_mr(app.gitlab_mrs.first().cloned().unwrap_or_else(|| {
            let mut pr: gitlab::GitLabMergeRequest = serde_json::from_str(r#"{"iid":5,"title":"x"}"#).unwrap();
            pr.host = GitHost::GitHub;
            pr
        }));
        app.show_gitlab_mr_changes();
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        let viewer = app.gitlab_mr_viewer.as_ref().unwrap();
        let detail = viewer.detail.as_ref().unwrap_or_else(|| panic!("{:?}", viewer.error));
        let said: Vec<&str> = detail.notes.iter().map(|note| note.body.as_str()).collect();
        assert_eq!(
            said,
            ["Hello", "**Requested changes**", "**Approved these changes**\n\nFine", "Why?", "Because", "Why?", "Because", "Why?", "Because"],
            "in order, without the empty and unsent reviews"
        );
        assert!(detail.notes_complete);
        let inline: Vec<_> = detail.discussions.iter().filter(|talk| talk.position().is_some()).collect();
        let places: Vec<_> = inline.iter().map(|talk| talk.location_label().unwrap()).collect();
        assert_eq!(places, ["src/a.rs:7", "src/a.rs:2", "src/a.rs"], "an outdated comment has no line");
        assert_eq!(inline[1].position().unwrap().old_line, Some(2));
        assert_eq!(inline.iter().map(|talk| talk.is_resolved()).collect::<Vec<_>>(), [false, true, false]);
        let changes = viewer.changes.as_ref().unwrap();
        assert!(changes[1].new_file && changes[1].diff.is_empty());
        assert!(changes[2].renamed_file && changes[2].old_path == "old.rs" && changes[3].deleted_file);
        assert_eq!(app.doc_tab_title(DocTab::GitLabMr), "#5 Add search");
    });

    // A long discussion comes in pages, and each page asks after the previous one.
    server.route(GRAPHQL, 200, &graphql("", &detail(page(&comment("Hello", 1), Some("next")))));
    let account = account(&server);
    let asked = server.hits(GRAPHQL);
    let request = std::thread::spawn(move || account.merge_request(&project(), 5).unwrap());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while server.hits(GRAPHQL) < asked + 2 {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    server.route(GRAPHQL, 200, &graphql("", &detail(page("", None))));
    assert!(request.join().unwrap().notes.iter().filter(|note| note.body == "Hello").count() >= 2);
    assert!(server.requests().last().unwrap().contains(r#""comments":"next""#));
}

#[test]
fn workflow_runs_show_the_latest_of_each_and_their_logs() {
    let server = server();
    let runs_path = format!("{REPO}/actions/runs");
    let first = [
        run(4, "Lint", "completed", "\"success\""),
        run(3, "CI", "in_progress", "null"),
        run(2, "CI", "completed", "\"failure\""),
    ];
    server.route(&runs_path, 200, &runs(&first));
    let job = |status: &str, conclusion: &str, end: &str| {
        format!(
            r#"{{"total_count":1,"jobs":[{{"id":70,"name":"build","workflow_name":"CI","status":"{status}","conclusion":{conclusion},
            "started_at":"2026-02-28T23:59:30Z","completed_at":{end},"html_url":"https://github.test/job"}}]}}"#
        )
    };
    let jobs_path = format!("{runs_path}/3/jobs");
    server.route(&jobs_path, 200, &job("in_progress", "null", "null"));
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        let all = &app.gitlab_pipelines_by_sha["aaa"];
        let shown = gitlab::shown_pipelines(all);
        assert_eq!(shown.iter().map(|run| run.id).collect::<Vec<_>>(), [4, 3], "a repeated workflow shows its newest run");
        let main = gitlab::main_pipeline(all).unwrap();
        assert_eq!(main.title(), "CI #3", "the unfinished one matters more than the one that passed");
        assert!(app.has_active_gitlab_pipelines());
        app.open_gitlab_pipeline(main);
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        let job = app.gitlab_pipeline_viewer.as_ref().unwrap().jobs[0].clone();
        assert_eq!((job.stage.as_str(), job.status.as_str(), job.duration), ("CI", "running", None));
        app.select_gitlab_job(job);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        let error = app.gitlab_pipeline_viewer.as_ref().unwrap().log_error.clone().unwrap();
        assert!(error.contains("when a job finishes"), "{error}");
    });

    // When the job finishes, its log appears by itself. GitHub keeps logs on another server,
    // which must not see the token.
    let storage = TestServer::with_routes(&[(
        "/log",
        "\u{feff}2026-05-02T10:00:00.1234567Z ##[group]Run make\n2026-05-02T10:00:00.2Z \u{1b}[31mbad\u{1b}[0m\n2026-05-02T10:00:00.3Z ##[endgroup]\n2026-05-02T10:00:01Z\n2026-05-02T10:00:01.5Z ##[error]exit code 2\nplain Z",
    )]);
    server.route(&format!("{REPO}/actions/jobs/70/logs"), 302, &format!("{}/log?sig=1", storage.url));
    server.route(&jobs_path, 200, &job("completed", "\"failure\"", "\"2026-03-01T00:01:00Z\""));
    server.route(&runs_path, 200, &runs(&[first[0].clone(), run(3, "CI", "completed", "\"failure\"")]));
    app.update(cx, |app, _| app.fetch_gitlab_pipelines());
    settle(&app, cx);
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        let viewer = app.gitlab_pipeline_viewer.as_ref().unwrap();
        assert_eq!((viewer.pipeline.status.as_str(), viewer.jobs[0].duration), ("failed", Some(90.0)));
        assert_eq!(viewer.log_lines.as_ref().map(|lines| lines.join("\n")).as_deref(), Some("Run make\nbad\n\nError: exit code 2\nplain Z"), "{:?}", viewer.log_error);
        assert!(!app.has_active_gitlab_pipelines());
    });
    let seen = storage.requests();
    assert!(seen.len() == 1 && !seen[0].contains(TOKEN), "{seen:?}");
}

#[test]
fn issues_open_with_comments_and_follow_the_filter() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| app.open_gitlab_issue(app.gitlab_issues[0].clone()));
    settle(&app, cx);
    app.update(cx, |app, _| {
        let viewer = app.gitlab_issue_viewer.as_ref().unwrap();
        let detail = viewer.detail.as_ref().unwrap_or_else(|| panic!("{:?}", viewer.error));
        assert_eq!((detail.notes[0].body.as_str(), detail.notes[0].author.username.as_str()), ("Me too", "lee"));
        assert_eq!(detail.issue.milestone.as_ref().unwrap().title, "v2");
        app.gitlab_issues_filter = "Closed";
        app.fetch_gitlab_issues();
    });
    settle(&app, cx);
    let requests = server.requests();
    assert!(requests.iter().any(|request| request.contains("issues(states: OPEN")));
    assert!(requests.last().unwrap().contains("issues(states: CLOSED"));
}

#[test]
fn browsing_searches_every_repository() {
    let server = server();
    let many = vec![REPO_JSON.replace("team/app\"", "team/other\""); 100].join(",");
    server.route("/api/v3/user/repos?sort=pushed&per_page=100&page=1", 200, &format!("[{many}]"));
    server.route("/api/v3/user/repos?sort=pushed&per_page=100&page=2", 200, &format!("[{REPO_JSON}]"));
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| app.dialog("Clone repository", ""));
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert_eq!(app.dialog.as_ref().unwrap().clone_source_tab, "GitHub", "the connected service opens first");
        assert_eq!(app.github_account.browse_projects.len(), 100, "without a search, only the newest");
        assert!(app.gitlab_account.browse_projects.is_empty());
        // The Clone dialog has a search of its own.
        app.repo_search = "something else".into();
        app.dialog.as_mut().unwrap().clone_repo_search = "TEAM/APP".into();
        app.search_projects_to_clone(GitHost::GitHub);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        let [found] = &app.github_account.browse_projects[..] else { panic!("{:?}", app.github_account.browse_error) };
        assert_eq!((found.preferred_clone_url(), found.visibility.as_str()), ("git@github.test:team/app.git", "private"));
        assert_eq!(found.open_issues_count, None, "GitHub's count includes pull requests");
    });
}

#[test]
fn both_services_work_together() {
    let (github, gitlab) = (server(), super::gitlab_action_tests::server());
    // Remotes are matched by host name, so the two need different ones.
    let gitlab_url = gitlab.url.replace("127.0.0.1", "localhost");
    gitlab.route("/api/v4/merge_requests", 200, r#"[{"iid":5,"project_id":9,"title":"On GitLab","state":"opened","updated_at":"2026-05-03"}]"#);
    gitlab.route("/api/v4/issues", 200, "[]");
    gitlab.route("/api/v4/user", 200, r#"{"id":1,"username":"sammy"}"#);
    let cx = &mut TestAppContext::single();
    let (repo, app) = connected(&github, cx);
    gitlab::save_token_keychain(GitHost::GitLab, &gitlab_url, "gitlab-token").unwrap();
    repo.git(&["remote", "add", "mirror", "git@localhost:group/app.git"]);
    refresh(&app, cx);
    app.update(cx, |app, _| {
        app.session.preferences.gitlab.server_url = gitlab_url;
        app.session.preferences.gitlab.enabled = true;
        app.detect_gitlab_project(true);
        assert_eq!(app.repo_host(), Some(GitHost::GitHub), "origin decides");
        assert_eq!(app.requests_label(), "Merge & Pull Requests");
        app.show_launchpad();
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        let data = app.launchpad_data.as_ref().unwrap();
        let found: Vec<_> = data.merge_requests.iter().map(|mr| (mr.number(), mr.launchpad_key())).collect();
        assert_eq!(found, [("!5".into(), "mr:9:5".into()), ("#5".to_string(), "github-pr:9:5".to_string())]);
        assert_eq!((data.username(GitHost::GitLab), data.username(GitHost::GitHub)), (Some("sammy"), Some("sam")));
        let review = &data.merge_requests[1];
        assert_eq!(review.launchpad_bucket("sam"), gitlab::LaunchpadMrBucket::NeedsMyReview, "asked through a team");
        assert_eq!(data.issues.len(), 1);
    });

    // One service failing still shows the other, and says which one failed.
    gitlab.route("/api/v4/user", 401, "");
    app.update(cx, |app, _| app.fetch_launchpad(true));
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert!(app.launchpad_error.as_ref().unwrap().contains("GitLab rejected the token"));
        assert_eq!(app.launchpad_data.as_ref().unwrap().merge_requests.len(), 1);
        // Leaving GitLab does not disturb the repository on GitHub, or what is open from there.
        app.open_gitlab_mr(app.gitlab_mrs[0].clone());
        app.open_gitlab_issue(app.gitlab_issues[0].clone());
    });
    let asked = github.hits(REPO);
    app.update(cx, |app, _| {
        app.toggle_host(GitHost::GitLab);
        assert!(app.gitlab_mrs.len() == 1 && app.gitlab_issues.len() == 1 && !app.gitlab_pipelines_by_sha.is_empty());
        assert!(app.gitlab_mr_detail_rx.is_some() && app.gitlab_issue_detail_rx.is_some(), "still loading");
        app.toggle_host(GitHost::GitLab);
    });
    settle(&app, cx);
    app.update(cx, |app, _| {
        assert!(app.gitlab_issue_viewer.as_ref().unwrap().detail.is_some());
        let mut from_gitlab = app.gitlab_mrs[0].clone();
        from_gitlab.host = GitHost::GitLab;
        app.open_gitlab_mr_in_project(project(), from_gitlab);
        app.clear_host_token(GitHost::GitLab);
        assert!(app.gitlab_mr_viewer.is_none() && app.gitlab_mr_detail_rx.is_none(), "it came from GitLab");
        assert!(app.gitlab_issue_viewer.is_some());
        app.detect_gitlab_project(false);
    });
    settle(&app, cx);
    assert_eq!(github.hits(REPO), asked, "the project is still remembered");
    app.read_with(cx, |app, _| {
        assert!(app.repo_host() == Some(GitHost::GitHub) && app.gitlab_mrs.len() == 1);
        assert!(app.github_account.has_saved_token && app.launchpad_error.is_none());
        assert_eq!(app.requests_label(), "Pull Requests");
    });
    assert!(!github.requests().iter().any(|request| request.contains("gitlab-token")));
    assert!(!gitlab.requests().iter().any(|request| request.contains(TOKEN)));
}

#[test]
fn server_addresses_and_remotes_are_understood() {
    let normal = |url| GitHost::GitHub.normalize_server_url(url);
    for url in ["", "github.com", "https://www.github.com/", "https://api.github.com", "https://github.com/settings"] {
        assert_eq!(normal(url).unwrap(), "https://github.com", "{url}");
    }
    for url in ["corp.ghe.com", "https://api.corp.ghe.com/", "https://corp.ghe.com/team"] {
        assert_eq!(normal(url).unwrap(), "https://corp.ghe.com", "{url}");
    }
    assert_eq!(normal("code.corp.test:8443/").unwrap(), "https://code.corp.test:8443");
    let error = normal("https://bad host").unwrap_err();
    assert!(error.contains("GitHub server URL (for example https://github.com)"), "{error}");
    for url in ["git@github.com:team/app.git", "https://github.com/team/app", "ssh://git@ssh.github.com:443/team/app.git"] {
        let found = gitlab::detect_matching_remote(GitHost::GitHub, &[("origin".into(), url.into())], "https://github.com").unwrap();
        assert_eq!((found.host, found.project_path.as_str()), (GitHost::GitHub, "team/app"), "{url}");
    }
    // Settings saved before GitHub existed still load, with GitHub off.
    let old: Preferences = serde_json::from_str("{}").unwrap();
    assert!(!old.github.enabled && old.github.server_url == "https://github.com");
}

#[test]
fn a_push_and_refresh_check_again_without_gitlab() {
    let server = server();
    let cx = &mut TestAppContext::single();
    let (repo, app) = connected(&server, cx);
    let bare = tempfile::tempdir().unwrap();
    let path = bare.path().to_str().unwrap();
    git::run(path, &["init", "--bare", "-b", "main"]).unwrap();
    repo.git(&["remote", "set-url", "--push", "origin", path]);
    let runs = format!("{REPO}/actions/runs");
    app.update(cx, |app, _| {
        app.action("Push", &["push", "--set-upstream", "--", "origin", "refs/heads/main:refs/heads/main"]);
    });
    finish_task(&app, cx);
    settle(&app, cx);
    app.update(cx, |app, _| assert_eq!(app.gitlab_push_pipeline_checks.len(), 3, "{}", app.notice));
    let before = (server.hits(&runs), server.hits(GRAPHQL));
    refresh(&app, cx);
    settle(&app, cx);
    assert!(server.hits(&runs) > before.0 && server.hits(GRAPHQL) >= before.1 + 2);
    // The timers follow GitHub's own settings.
    app.update(cx, |app, _| {
        app.gitlab_push_pipeline_checks.clear();
        let long_ago = std::time::Instant::now() - Duration::from_secs(4000);
        app.gitlab_last_pipeline_poll = long_ago;
        app.gitlab_last_mr_poll = long_ago;
        app.gitlab_last_issue_poll = long_ago;
        let cfg = &mut app.session.preferences.github;
        cfg.pipeline_poll_configured = true;
        (cfg.pipeline_poll_secs, cfg.mr_poll_secs, cfg.issue_poll_secs) = (0, 0, 0);
        assert!(!app.poll_gitlab_timers());
        app.session.preferences.github.mr_poll_secs = 30;
        assert!(app.poll_gitlab_timers());
    });
    settle(&app, cx);
}

#[test]
fn a_fork_with_the_same_branch_name_is_not_your_branch() {
    let server = server();
    server.route(GRAPHQL, 200, &graphql(&pull(5, "").replace("\"isCrossRepository\":false", "\"isCrossRepository\":true"), "null"));
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        let pr = app.gitlab_mrs[0].clone();
        assert!(pr.from_fork);
        app.clone_launchpad_mr_repo(&pr);
        assert_eq!(app.dialog.as_ref().unwrap().clone_branch, None, "the branch is not in the repository to clone");
    });
    settle(&app, cx);
}

/// A pull request with these parts of its discussion.
fn talk(parts: &[(&str, String)]) -> (u16, String) {
    let parts: String = parts.iter().map(|(name, list)| format!(r#","{name}":{list}"#)).collect();
    (200, graphql("", &pull(5, &parts)))
}

fn says(body: &str) -> String {
    format!(r#"{{"body":"{body}","author":{{"login":"lee"}},"createdAt":"2026-05-01T10:00:00Z"}}"#)
}

fn thread(body: &str) -> String {
    format!(r#"{{"isResolved":false,"path":"a.rs","line":1,"diffSide":"RIGHT","comments":{}}}"#, page(&says(body), None))
}

/// A list that says there is more, but not where.
fn lost(nodes: &str) -> String {
    page(nodes, Some("")).replace(r#""endCursor":"""#, r#""endCursor":null"#)
}

#[test]
fn lists_of_different_lengths_are_each_read_once() {
    let server = TestServer::start(vec![
        talk(&[
            ("comments", page(&says("one"), Some("c1"))),
            ("reviews", page(&says("review"), None)),
            ("reviewThreads", page(&thread("first"), Some("t1"))),
        ]),
        talk(&[("comments", page(&says("two"), None)), ("reviewThreads", page("", Some("t2")))]),
        // A server that sends a finished list again anyway must not repeat it.
        talk(&[("comments", page(&says("one"), Some("c1"))), ("reviewThreads", page(&thread("last"), None))]),
    ]);
    let detail = account(&server).merge_request(&project(), 5).unwrap();
    let said: Vec<_> = detail.notes.iter().map(|note| note.body.as_str()).collect();
    assert_eq!(said, ["one", "two", "review", "first", "last"]);
    assert!(detail.notes_complete);
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    for (request, more) in requests.iter().zip([[true, true, true], [true, false, true], [false, false, true]]) {
        for (name, more) in ["moreComments", "moreReviews", "moreThreads"].into_iter().zip(more) {
            assert!(request.contains(&format!(r#""{name}":{more}"#)), "{name} {request}");
        }
    }
    assert!(requests[2].contains(r#""threads":"t2""#));
}

#[test]
fn a_list_that_never_ends_is_given_up() {
    // Each server stops after these answers, so one request more would fail.
    let quiet = || [("reviews", page("", None)), ("reviewThreads", page("", None))];
    let with = |comments: String| talk(&[&[("comments", comments)], &quiet()[..]].concat());
    for (answers, said) in [
        (vec![with(lost(&says("one")))], 1),
        (vec![with(page(&says("one"), Some("")))], 1),
        (vec![with(page(&says("one"), Some("same"))), with(page(&says("two"), Some("same")))], 2),
        ((1..=5).map(|n| with(page(&says("more"), Some(&n.to_string())))).collect(), 5),
    ] {
        let detail = account(&TestServer::start(answers)).merge_request(&project(), 5).unwrap();
        assert_eq!((detail.notes.len(), detail.notes_complete), (said, false), "it is marked as incomplete");
    }
    let issue = issue(3, "OPEN", &format!(r#","talk":{}"#, lost(&says("one"))));
    let server = TestServer::start(vec![(200, format!(r#"{{"data":{{"repository":{{"issue":{issue}}}}}}}"#))]);
    let detail = account(&server).issue(&project(), 3).unwrap();
    assert_eq!((detail.notes.len(), detail.notes_complete), (1, false));

    let files = vec![r#"{"filename":"a.rs"}"#; 100].join(",");
    let server = TestServer::with_routes(&[(&format!("{REPO}/pulls/5/files"), &format!("[{files}]"))]);
    let error = account(&server).changes(&project(), 5).unwrap_err();
    assert!(error.contains("more pages than expected"), "{error}");
    let repos = vec![REPO_JSON; 100].join(",");
    server.route("/api/v3/user/repos", 200, &format!("[{repos}]"));
    let found = account(&server).projects("app").unwrap();
    assert!(found.len() == 500 && found.cut);
    assert_eq!(server.requests().len(), 10);
    let newest = account(&server).projects("").unwrap();
    assert!(newest.len() == 100 && GitHost::GitHub.browse_note(&newest).unwrap().contains("repositories"));
    // A server that names the next page is believed.
    server.set_last_page(5);
    assert!(!account(&server).projects("app").unwrap().cut);
    assert_eq!(account(&server).changes(&project(), 5).unwrap().len(), 500);
}

#[test]
fn redirects_stay_on_the_same_server() {
    let other = TestServer::with_routes(&[("/elsewhere", REPO_JSON)]);
    let server = server();
    // GitHub answers this way for a renamed repository.
    let old = git_host::ProjectRef { id: 9, path: "team/old".into() };
    server.route("/api/v3/repos/team/old", 302, &format!("{}{REPO}", server.url));
    assert_eq!(account(&server).project(&old).unwrap().path_with_namespace, "team/app");
    server.route("/api/v3/repos/team/old", 302, &format!("{}/elsewhere", other.url));
    let error = account(&server).project(&old).unwrap_err();
    assert!(error.contains(&other.url) && error.contains("Check the server URL"), "{error}");
    assert!(!other.requests().iter().any(|request| request.contains(TOKEN)));
    server.route(GRAPHQL, 302, &format!("{}/elsewhere", other.url));
    let error = account(&server).merge_requests(&project()).unwrap_err();
    assert!(error.contains("redirected the request (HTTP 302)"), "{error}");
}

#[test]
fn job_logs_can_be_gone_and_only_real_times_are_removed() {
    let server = server();
    let log = format!("{REPO}/actions/jobs/70/logs");
    server.route(&log, 410, r#"{"message":"Gone"}"#);
    assert!(account(&server).job_log(&project(), 70).unwrap_err().contains("because it is too old"));
    let kept = [
        "2026x05x02x10x00x00Z a", "2026-13-02T10:00:00Z b", "2026-05-32T10:00:00Z c", "2026-05-02T24:00:00Z d",
        "2026-05-02T10:00:00.Z e", "2026-05-02T10:00:00junkZ f", "+026-05-02T10:00:00Z g", "2026-05-02T10:00Z",
    ]
    .join("\n");
    server.route(&log, 200, &format!("{kept}\n2026-05-02T10:00:00.25Z real"));
    assert_eq!(account(&server).job_log(&project(), 70).unwrap(), format!("{kept}\nreal"));
}

#[test]
fn launchpad_shows_whatever_the_token_may_read() {
    let server = server();
    let data = |created: &str| {
        format!(r#"{{"data":{{"viewer":{{"login":"sam"}},"createdIssues":{created}}},"errors":[{{"message":"Not allowed"}}]}}"#)
    };
    server.route(GRAPHQL, 200, &data(&format!(r#"{{"nodes":[{}]}}"#, issue(3, "OPEN", ""))));
    let found = account(&server).launchpad().unwrap();
    assert!(found.issues.len() == 1 && found.merge_requests.is_empty());
    assert_eq!(found.problem.unwrap(), "Some GitHub items may be missing. GitHub: Not allowed");
    server.route(GRAPHQL, 200, &data("null"));
    assert_eq!(account(&server).launchpad().unwrap_err(), "GitHub: Not allowed");
}

#[test]
fn a_list_with_more_than_one_page_says_so() {
    let server = server();
    let load = || {
        let account = account(&server);
        (
            account.merge_requests(&project()).unwrap().note(),
            account.issues(&project(), "opened").unwrap().note(),
            account.launchpad().unwrap().problem,
        )
    };
    assert_eq!(load(), (None, None, None));
    let more = graphql(&pull(5, ""), "null")
        .replace(r#""created":{"nodes""#, r#""created":{"pageInfo":{"hasNextPage":true,"endCursor":"a"},"nodes""#)
        .replace(r#""pullRequests":{"nodes""#, r#""pullRequests":{"pageInfo":{"hasNextPage":true,"endCursor":"a"},"nodes""#)
        .replace(r#""issues":{"nodes""#, r#""issues":{"pageInfo":{"hasNextPage":true,"endCursor":"a"},"nodes""#);
    server.route(GRAPHQL, 200, &more);
    let note = Some("Only the 1 most recently updated are shown.".to_string());
    assert_eq!(load(), (note.clone(), note, Some("Only the newest 50 items of a long GitHub list are shown.".into())));
    for request in server.requests() {
        assert!(request.contains("hasNextPage"), "{request}");
    }
}

#[test]
fn a_run_that_left_the_newest_page_is_not_shown_as_running() {
    let server = server();
    let path = format!("{REPO}/actions/runs");
    server.route(&path, 200, &runs(&[run(1, "CI", "in_progress", "null")]));
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    server.route(&path, 200, &runs(&[run(2, "CI", "completed", "\"success\"")]));
    app.update(cx, |app, _| {
        assert!(app.has_active_gitlab_pipelines());
        app.fetch_gitlab_pipelines();
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.gitlab_pipelines_by_sha["aaa"].iter().map(|run| run.id).collect::<Vec<_>>(), [2]);
        assert!(!app.has_active_gitlab_pipelines());
    });
}

#[test]
fn one_run_can_be_read_alone() {
    let server = server();
    server.route(&format!("{REPO}/actions/runs/4"), 200, &run(4, "CI", "completed", "\"failure\""));
    let run = account(&server).pipeline(&project(), 4).unwrap();
    assert_eq!((run.id, run.status.as_str(), run.title().as_str()), (4, "failed", "CI #4"));
}

#[test]
fn the_first_250_commits_are_not_all() {
    let server = server();
    let path = format!("{REPO}/pulls/5/commits");
    let commits = |count: usize| format!("[{}]", vec![r#"{"commit":{"message":"m"}}"#; count].join(","));
    server.set_last_page(1);
    for (count, cut) in [(249, false), (250, true)] {
        server.route(&path, 200, &commits(count));
        assert_eq!(account(&server).commit_messages(&project(), 5).unwrap().cut, cut);
    }
    let files = |count: usize| format!("[{}]", vec![r#"{"filename":"a.rs"}"#; count].join(","));
    for (count, cut) in [(2999, false), (3000, true)] {
        server.route(&format!("{REPO}/pulls/5/files"), 200, &files(count));
        let changes = account(&server).changes(&project(), 5).unwrap();
        assert_eq!(gitlab::missing_files(GitHost::GitHub, &changes).is_some(), cut);
    }
}

#[test]
fn a_repository_without_a_number_still_opens() {
    let server = server();
    let pr = pull(5, &format!(r#","comments":{},"reviews":{1},"reviewThreads":{1}"#, page(&says("Hello"), None), page("", None)))
        .replace(r#""databaseId":9"#, r#""databaseId":null"#);
    server.route(GRAPHQL, 200, &graphql(&pr, &pr));
    server.route(&format!("{REPO}/pulls/5/files"), 200, r#"[{"filename":"a.rs","patch":"@@ -1 +1 @@\n-a\n+b"}]"#);
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        let pr = app.gitlab_mrs[0].clone();
        assert_eq!((pr.project_id, pr.launchpad_key().as_str()), (0, "github-pr:team/app:5"));
        app.open_gitlab_mr_in_project(pr.project_ref(), pr.clone());
        app.show_gitlab_mr_changes();
        app.select_launchpad_mr(pr);
    });
    settle(&app, cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.gitlab_mr_viewer.as_ref().unwrap().changes.as_ref().unwrap().len(), 1);
        assert_eq!(app.launchpad_mr_discussions.len(), 1, "{:?}", app.launchpad_mr_discussions_error);
    });
    // GitLab finds a project only by its number.
    assert!(!git_host::ProjectRef { id: 0, path: "a/b".into() }.is_known(GitHost::GitLab));
    assert!(!git_host::ProjectRef { id: 9, path: String::new() }.is_known(GitHost::GitHub));
}

#[test]
fn a_token_removed_outside_the_app_is_noticed() {
    let server = server();
    server.route("/api/v3/user/repos", 200, "[]");
    let cx = &mut TestAppContext::single();
    let (_repo, app) = connected(&server, cx);
    app.update(cx, |app, _| {
        assert_eq!(app.github_account.keychain_checked_url, server.url);
        gitlab::delete_token_keychain(GitHost::GitHub, &server.url).unwrap();
        app.fetch_browse_projects(GitHost::GitHub, "");
        assert!(!app.github_account.has_saved_token && !app.github_account.browse_loading);
        // A token found again counts at once, without another look at the keychain.
        gitlab::save_token_keychain(GitHost::GitHub, &server.url, TOKEN).unwrap();
        app.github_account.keychain_checked_url.clear();
        app.detect_gitlab_project(true);
        assert!(app.github_account.has_saved_token && app.github_account.keychain_checked_url == server.url);
        // Each search box loads what it asks for.
        app.browse_host_if_needed(GitHost::GitHub, "one");
        app.browse_host_if_needed(GitHost::GitHub, " one ");
    });
    settle(&app, cx);
    assert_eq!(server.hits("/api/v3/user/repos"), 1);
    app.update(cx, |app, _| app.browse_host_if_needed(GitHost::GitHub, ""));
    settle(&app, cx);
    assert_eq!(server.hits("/api/v3/user/repos"), 2);
}
