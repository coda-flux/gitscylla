//! Read-only GitHub client. It fills the same data types as the GitLab client.
//!
//! Safety guarantees:
//! - Requests only read: REST calls are HTTP `GET`, and GraphQL calls (always an HTTP `POST`)
//!   carry `query` documents, never a mutation.
//! - Tokens are stored in the macOS Keychain and reach `curl` through its standard input, so they
//!   never appear in `session.json` or a process list.

use crate::git_host::{GitHost, Listing};
use crate::gitlab::*;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

pub const DEFAULT_SERVER_URL: &str = "https://github.com";

/// Accepts github.com, `*.ghe.com`, and GitHub Enterprise Server addresses.
pub fn normalize_server_url(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() {
        return Ok(DEFAULT_SERVER_URL.into());
    }
    let url = crate::gitlab::normalize_server_url(raw).map_err(|error| error.replace("GitLab", "GitHub").replace("gitlab", "github"))?;
    match extract_host(&url).as_deref() {
        Some("github.com" | "www.github.com" | "api.github.com") => Ok(DEFAULT_SERVER_URL.into()),
        // The API of a company on ghe.com has its own address.
        Some(host) if host.ends_with(".ghe.com") => Ok(format!("https://{}", host.strip_prefix("api.").unwrap_or(host))),
        _ => Ok(url),
    }
}

/// The scheme, host and port of an address.
fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let server = rest.split(['/', '?']).next().unwrap_or("").to_ascii_lowercase();
    let usual_port = if scheme.eq_ignore_ascii_case("https") { ":443" } else { ":80" };
    format!("{}://{}", scheme.to_ascii_lowercase(), server.strip_suffix(usual_port).unwrap_or(&server))
}

/// The REST and GraphQL addresses of a server.
fn api_urls(server_url: &str) -> Result<(String, String), String> {
    let base = normalize_server_url(server_url)?;
    let host = extract_host(&base).unwrap_or_default();
    Ok(if host == "github.com" || host.ends_with(".ghe.com") {
        (format!("https://api.{host}"), format!("https://api.{host}/graphql"))
    } else {
        (format!("{base}/api/v3"), format!("{base}/api/graphql"))
    })
}

/// Sends a GET, or a POST with `body`. Only a job log may come from another server.
fn request(url: &str, token: &str, body: Option<&Value>, from_elsewhere: bool) -> Result<(u16, String, String), String> {
    let quoted = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
    let token: String = token.trim().chars().filter(|c| !c.is_control()).collect();
    if token.is_empty() {
        return Err("No GitHub Personal Access Token configured".into());
    }
    let mut config = format!(
        "header = \"Authorization: Bearer {}\"\nheader = \"Accept: application/vnd.github+json\"\nheader = \"X-GitHub-Api-Version: 2022-11-28\"\n",
        quoted(&token)
    );
    if let Some(body) = body {
        config.push_str(&format!(
            "request = \"POST\"\nheader = \"Content-Type: application/json\"\ndata-raw = \"{}\"\n",
            quoted(&body.to_string())
        ));
        return curl(GitHost::GitHub, url, &config);
    }
    // GitHub redirects requests for a repository that has been renamed. curl does not send the
    // token to another server.
    config.push_str("location\nmax-redirs = 5\nproto-redir = \"=http,https\"\nwrite-out = \"\\n%{url_effective}\\n%header{link}\\n%{http_code}\"\n");
    let (status, answer, link) = curl(GitHost::GitHub, url, &config)?;
    let (body, answered) = answer.rsplit_once('\n').unwrap_or((&answer, url));
    if !from_elsewhere && origin(answered) != origin(url) {
        return Err(format!(
            "GitHub redirected the request to {}. Check the server URL in Preferences → Integrations.",
            origin(answered)
        ));
    }
    Ok((status, body.to_string(), link))
}

fn check(status: u16, body: String) -> Result<String, String> {
    if (200..300).contains(&status) {
        return Ok(body);
    }
    let message = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|value| value["message"].as_str().map(str::to_string))
        .unwrap_or_else(|| body.trim().chars().take(160).collect());
    Err(match status {
        300..=399 => format!("GitHub redirected the request (HTTP {status}). Check the server URL in Preferences → Integrations."),
        401 => "GitHub rejected the token (401 Unauthorized). Check that your Personal Access Token is valid and not expired.".into(),
        403 | 429 if message.to_lowercase().contains("rate limit") => {
            "GitHub's request limit has been reached. Try again later, or check less often in Preferences → Integrations.".into()
        }
        403 => format!("GitHub denied access (403 Forbidden). Check the token's permissions. {message}").trim_end().into(),
        404 => "GitHub repository or endpoint not found (404). Check the server URL, and that the token can read this repository.".into(),
        _ if message.is_empty() => format!("GitHub returned HTTP {status}"),
        _ => format!("GitHub returned HTTP {status}: {message}"),
    })
}

fn get<T: DeserializeOwned>(server_url: &str, token: &str, path: &str) -> Result<T, String> {
    get_page(server_url, token, path).map(|(answer, _)| answer)
}

/// Returns the answer and the `Link` header.
fn get_page<T: DeserializeOwned>(server_url: &str, token: &str, path: &str) -> Result<(T, String), String> {
    let (rest, _) = api_urls(server_url)?;
    let (status, body, link) = request(&format!("{rest}/{path}"), token, None, false)?;
    let answer = serde_json::from_str(&check(status, body)?).map_err(|error| format!("Unexpected GitHub response: {error}"))?;
    Ok((answer, link))
}

/// More pages than any list has, in case a server never says that it is done.
const MAX_PAGES: usize = if cfg!(test) { 5 } else { 100 };

/// Collects every page of a REST list. `page` turns one response into its items.
fn get_pages<T: DeserializeOwned, I>(
    server_url: &str,
    token: &str,
    path: &str,
    items: impl Fn(T) -> Vec<I>,
) -> Result<Vec<I>, String> {
    let mut all = Vec::new();
    for page in 1..=MAX_PAGES {
        let (answer, link) = get_page(server_url, token, &format!("{path}?per_page=100&page={page}"))?;
        let batch = items(answer);
        let last_page = !has_next_page(&link, batch.len());
        all.extend(batch);
        if last_page {
            return Ok(all);
        }
    }
    Err("GitHub sent more pages than expected, so the list could not be completed.".into())
}

#[derive(Deserialize)]
struct Answer<T> {
    data: Option<T>,
    #[serde(default)]
    errors: Vec<AnswerError>,
}

#[derive(Deserialize)]
struct AnswerError {
    #[serde(default)]
    message: String,
}

/// Runs a read-only GraphQL query. GitHub leaves out parts the token may not read and explains
/// them, so the explanation comes back beside whatever data there is.
fn query<T: DeserializeOwned>(server_url: &str, token: &str, query: &str, variables: Value) -> Result<(T, String), String> {
    let (_, graphql) = api_urls(server_url)?;
    let (status, body, _) = request(&graphql, token, Some(&json!({ "query": query, "variables": variables })), false)?;
    let answer: Answer<T> =
        serde_json::from_str(&check(status, body)?).map_err(|error| format!("Unexpected GitHub response: {error}"))?;
    let mut reasons: Vec<String> = answer.errors.into_iter().map(|error| error.message).collect();
    reasons.dedup();
    let reason = match reasons.join("; ") {
        reason if reason.is_empty() => "GitHub returned no data".to_string(),
        reason => format!("GitHub: {reason}"),
    };
    match answer.data {
        Some(data) => Ok((data, reason)),
        None => Err(reason),
    }
}

/// `owner/name` made safe for a REST address.
fn repo_path(path: &str) -> String {
    format!("repos/{}", percent_encode_project_path(path).replace("%2F", "/"))
}

fn repo_variables(path: &str) -> Value {
    let (owner, name) = path.split_once('/').unwrap_or(("", path));
    json!({ "owner": owner, "name": name })
}

// ---- Responses ----

/// Lists can be missing, or have gaps, when the token may not read something.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct List<T> {
    #[serde(default = "Vec::new")]
    nodes: Vec<Option<T>>,
    page_info: Option<PageInfo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

fn has_more<T>(list: &List<T>) -> bool {
    list.page_info.as_ref().is_some_and(|page| page.has_next_page)
}

fn listing<T, U: From<T>>(list: List<T>) -> Listing<U> {
    let cut = has_more(&list);
    Listing::new(items(Some(list)).into_iter().map(U::from).collect(), cut)
}

fn items<T>(list: Option<List<T>>) -> Vec<T> {
    list.into_iter().flat_map(|list| list.nodes).flatten().collect()
}

#[derive(Deserialize)]
struct Person {
    #[serde(default)]
    login: String,
    name: Option<String>,
}

/// A deleted account has no person; GitHub shows it as "ghost".
fn author(person: Option<Person>) -> GitLabAuthor {
    match person {
        Some(person) => GitLabAuthor { username: person.login, name: person.name.unwrap_or_default() },
        None => GitLabAuthor { username: "ghost".into(), name: String::new() },
    }
}

fn people(list: Option<List<Person>>) -> Vec<GitLabAuthor> {
    items(list).into_iter().map(|person| author(Some(person))).collect()
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoName {
    database_id: Option<u64>,
    name_with_owner: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewRequest {
    requested_reviewer: Option<Person>,
}

#[derive(Deserialize)]
struct State {
    state: String,
}

const PULL_REQUEST: &str = "number title body url state isDraft mergeable mergeStateStatus reviewDecision \
    headRefName baseRefName headRefOid isCrossRepository updatedAt totalCommentsCount \
    author { login ... on User { name } } assignees(first: 20) { nodes { login name } } \
    reviewRequests(first: 20) { nodes { requestedReviewer { ... on User { login name } } } } \
    labels(first: 20) { nodes { name } } statusCheckRollup { state } repository { databaseId nameWithOwner }";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRequest {
    number: u64,
    title: String,
    body: Option<String>,
    url: String,
    state: String,
    #[serde(default)]
    is_draft: bool,
    mergeable: Option<String>,
    merge_state_status: Option<String>,
    review_decision: Option<String>,
    head_ref_name: String,
    base_ref_name: String,
    head_ref_oid: Option<String>,
    #[serde(default)]
    is_cross_repository: bool,
    #[serde(default)]
    updated_at: String,
    total_comments_count: Option<u64>,
    author: Option<Person>,
    assignees: Option<List<Person>>,
    review_requests: Option<List<ReviewRequest>>,
    labels: Option<List<Label>>,
    status_check_rollup: Option<State>,
    repository: RepoName,
}

impl From<PullRequest> for GitLabMergeRequest {
    fn from(pr: PullRequest) -> Self {
        let checks = pr.status_check_rollup.map(|rollup| match rollup.state.as_str() {
            "SUCCESS" => "success",
            "FAILURE" | "ERROR" => "failed",
            _ => "running",
        });
        // GitLab gives one combined reason; pick the one that matters most.
        let status = match (pr.state.as_str(), pr.merge_state_status.as_deref()) {
            ("MERGED" | "CLOSED", _) => "not_open",
            _ if pr.is_draft => "draft_status",
            _ if pr.mergeable.as_deref() == Some("CONFLICTING") => "conflict",
            _ if checks == Some("failed") => "ci_must_pass",
            _ if pr.review_decision.as_deref() == Some("CHANGES_REQUESTED") => "requested_changes",
            _ if pr.review_decision.as_deref() == Some("REVIEW_REQUIRED") => "not_approved",
            _ if checks == Some("running") => "ci_still_running",
            (_, Some("BEHIND")) => "need_rebase",
            (_, Some("BLOCKED")) => "blocked_status",
            (_, Some("CLEAN" | "HAS_HOOKS" | "UNSTABLE")) => "mergeable",
            _ => "checking",
        };
        let short = format!("#{}", pr.number);
        Self {
            host: GitHost::GitHub,
            from_fork: pr.is_cross_repository,
            iid: pr.number,
            project_id: pr.repository.database_id.unwrap_or(0),
            title: pr.title,
            description: pr.body,
            state: open_state(&pr.state),
            draft: pr.is_draft,
            work_in_progress: false,
            web_url: pr.url,
            source_branch: pr.head_ref_name,
            target_branch: pr.base_ref_name,
            author: author(pr.author),
            assignees: people(pr.assignees),
            reviewers: items(pr.review_requests)
                .into_iter()
                .filter_map(|request| request.requested_reviewer)
                // Teams have no login here.
                .filter(|person| !person.login.is_empty())
                .map(|person| author(Some(person)))
                .collect(),
            labels: items(pr.labels).into_iter().map(|label| label.name).collect(),
            detailed_merge_status: Some(status.into()),
            merge_status: None,
            user_notes_count: pr.total_comments_count.unwrap_or(0),
            updated_at: pr.updated_at,
            sha: pr.head_ref_oid,
            references: Some(references(&pr.repository.name_with_owner, short)),
            head_pipeline: checks.map(|status| GitLabHeadPipeline { status: status.into() }),
        }
    }
}

fn open_state(state: &str) -> String {
    match state {
        "OPEN" => "opened".into(),
        other => other.to_lowercase(),
    }
}

fn references(repo: &str, short: String) -> GitLabReferences {
    GitLabReferences { full: format!("{repo}{short}"), relative: short.clone(), short }
}

const ISSUE: &str = "number title body url state updatedAt author { login ... on User { name } } \
    assignees(first: 20) { nodes { login name } } labels(first: 20) { nodes { name } } \
    milestone { title state } comments { totalCount } repository { databaseId nameWithOwner }";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Issue {
    number: u64,
    title: String,
    body: Option<String>,
    url: String,
    state: String,
    #[serde(default)]
    updated_at: String,
    author: Option<Person>,
    assignees: Option<List<Person>>,
    labels: Option<List<Label>>,
    milestone: Option<GitLabMilestone>,
    comments: Option<Count>,
    repository: RepoName,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Count {
    total_count: u64,
}

impl From<Issue> for GitLabIssue {
    fn from(issue: Issue) -> Self {
        Self {
            host: GitHost::GitHub,
            iid: issue.number,
            project_id: issue.repository.database_id.unwrap_or(0),
            title: issue.title,
            description: issue.body,
            state: open_state(&issue.state),
            web_url: issue.url,
            author: author(issue.author),
            assignees: people(issue.assignees),
            labels: items(issue.labels).into_iter().map(|label| label.name).collect(),
            milestone: issue.milestone,
            user_notes_count: issue.comments.map_or(0, |comments| comments.total_count),
            updated_at: issue.updated_at,
            references: Some(references(&issue.repository.name_with_owner, format!("#{}", issue.number))),
        }
    }
}

#[derive(Deserialize)]
struct Repository {
    id: u64,
    name: String,
    full_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    ssh_url: String,
    #[serde(default)]
    clone_url: String,
    default_branch: Option<String>,
    visibility: Option<String>,
    #[serde(default)]
    private: bool,
    description: Option<String>,
    pushed_at: Option<String>,
}

impl From<Repository> for GitLabProject {
    fn from(repo: Repository) -> Self {
        Self {
            host: GitHost::GitHub,
            id: repo.id,
            name: repo.name,
            path_with_namespace: repo.full_name,
            web_url: repo.html_url,
            ssh_url_to_repo: repo.ssh_url,
            http_url_to_repo: repo.clone_url,
            default_branch: repo.default_branch,
            visibility: repo.visibility.unwrap_or_else(|| if repo.private { "private" } else { "public" }.into()),
            description: repo.description,
            // GitHub's own count includes pull requests, so it would mislead here.
            open_issues_count: None,
            last_activity_at: repo.pushed_at.unwrap_or_default(),
        }
    }
}

// ---- Account and repositories ----

pub fn fetch_current_user(server_url: &str, token: &str) -> Result<GitLabUser, String> {
    #[derive(Deserialize)]
    struct User {
        id: u64,
        login: String,
        name: Option<String>,
        #[serde(default)]
        html_url: String,
    }
    let user: User = get(server_url, token, "user")?;
    Ok(GitLabUser { id: user.id, username: user.login, name: user.name.unwrap_or_default(), web_url: user.html_url })
}

pub fn fetch_project(server_url: &str, token: &str, path: &str) -> Result<GitLabProject, String> {
    get::<Repository>(server_url, token, &repo_path(path)).map(Into::into)
}

/// The most recently pushed repositories, or with a search, those the token can read that match.
pub fn fetch_accessible_projects(server_url: &str, token: &str, search: &str) -> Result<Listing<GitLabProject>, String> {
    let search = search.trim().to_lowercase();
    let mut found = Vec::new();
    let mut cut = false;
    for page in 1..=MAX_PAGES {
        let (batch, link): (Vec<Repository>, _) = get_page(server_url, token, &format!("user/repos?sort=pushed&per_page=100&page={page}"))?;
        cut = has_next_page(&link, batch.len());
        found.extend(batch.into_iter().map(GitLabProject::from).filter(|repo| {
            repo.path_with_namespace.to_lowercase().contains(&search)
                || repo.description.as_deref().unwrap_or("").to_lowercase().contains(&search)
        }));
        if !cut || search.is_empty() {
            break;
        }
    }
    Ok(Listing::new(found, cut))
}

// ---- Pull requests ----

#[derive(Deserialize)]
struct InRepository<T> {
    repository: Option<T>,
}

pub fn fetch_pull_requests(server_url: &str, token: &str, path: &str) -> Result<Listing<GitLabMergeRequest>, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Found {
        pull_requests: Option<List<PullRequest>>,
    }
    let text = format!(
        "query($owner: String!, $name: String!) {{ repository(owner: $owner, name: $name) {{ \
         pullRequests(states: OPEN, first: 50, orderBy: {{field: UPDATED_AT, direction: DESC}}) {{ {PAGE} nodes {{ {PULL_REQUEST} }} }} }} }}"
    );
    let (found, reason) = query::<InRepository<Found>>(server_url, token, &text, repo_variables(path))?;
    let list = found.repository.and_then(|repo| repo.pull_requests).ok_or(reason)?;
    Ok(listing(list))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    #[serde(default)]
    body: String,
    author: Option<Person>,
    #[serde(default)]
    created_at: String,
    /// Only reviews have a state.
    state: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    is_resolved: bool,
    path: String,
    line: Option<u64>,
    diff_side: Option<String>,
    comments: Option<List<Comment>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRequestTalk {
    comments: Option<List<Comment>>,
    reviews: Option<List<Comment>>,
    review_threads: Option<List<Thread>>,
    #[serde(flatten)]
    pull_request: PullRequest,
}

const PAGE: &str = "pageInfo { hasNextPage endCursor }";
const COMMENT: &str = "body createdAt author { login ... on User { name } }";

/// Collects a list that comes in pages.
struct Paged<T> {
    all: Vec<T>,
    after: Option<String>,
    /// There is another page to ask for.
    more: bool,
    complete: bool,
}

impl<T> Paged<T> {
    fn new() -> Self {
        Self { all: Vec::new(), after: None, more: true, complete: true }
    }

    fn add(&mut self, list: Option<List<T>>) {
        if !self.more {
            return;
        }
        self.more = false;
        let Some(list) = list else {
            self.complete = false;
            return;
        };
        let page = list.page_info.as_ref().filter(|page| page.has_next_page);
        if let Some(page) = page {
            // Without a new place to go on from, the same page would come back for ever.
            self.more = page.end_cursor.as_ref().is_some_and(|end| !end.is_empty()) && page.end_cursor != self.after;
            self.complete &= self.more;
            self.after.clone_from(&page.end_cursor);
        }
        self.all.extend(items(Some(list)));
    }
}

pub fn fetch_pull_request_detail(server_url: &str, token: &str, path: &str, number: u64) -> Result<GitLabMrDetail, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Found {
        pull_request: Option<PullRequestTalk>,
    }
    let text = format!(
        "query($owner: String!, $name: String!, $number: Int!, $comments: String, $reviews: String, $threads: String, \
         $moreComments: Boolean!, $moreReviews: Boolean!, $moreThreads: Boolean!) {{ \
         repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ {PULL_REQUEST} \
         comments(first: 100, after: $comments) @include(if: $moreComments) {{ {PAGE} nodes {{ {COMMENT} }} }} \
         reviews(first: 100, after: $reviews) @include(if: $moreReviews) {{ {PAGE} nodes {{ {COMMENT} state }} }} \
         reviewThreads(first: 50, after: $threads) @include(if: $moreThreads) {{ {PAGE} nodes {{ isResolved path line diffSide \
         comments(first: 100) {{ {PAGE} nodes {{ {COMMENT} }} }} }} }} }} }} }}"
    );
    let (mut comments, mut reviews, mut threads) = (Paged::new(), Paged::new(), Paged::new());
    let mut pages = 1..=MAX_PAGES;
    let pull_request = loop {
        let last = pages.next().is_none_or(|page| page == MAX_PAGES);
        let mut variables = repo_variables(path);
        variables["number"] = json!(number);
        variables["comments"] = json!(comments.after);
        variables["reviews"] = json!(reviews.after);
        variables["threads"] = json!(threads.after);
        variables["moreComments"] = json!(comments.more);
        variables["moreReviews"] = json!(reviews.more);
        variables["moreThreads"] = json!(threads.more);
        let (found, reason) = query::<InRepository<Found>>(server_url, token, &text, variables)?;
        let talk = found.repository.and_then(|repo| repo.pull_request).ok_or(reason)?;
        comments.add(talk.comments);
        reviews.add(talk.reviews);
        threads.add(talk.review_threads);
        if last || !(comments.more || reviews.more || threads.more) {
            break talk.pull_request;
        }
    };
    let more = comments.more || reviews.more || threads.more;
    let mut complete = !more && comments.complete && reviews.complete && threads.complete;
    let mut general = comments.all;
    general.extend(reviews.all);

    general.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    let mut ids = 1..;
    let mut note = |comment: Comment, resolved: Option<bool>| GitLabDiscussionNote {
        id: ids.next().unwrap_or(0),
        body: comment.body,
        author: author(comment.author),
        created_at: comment.created_at,
        system: false,
        resolvable: resolved.is_some(),
        resolved,
        position: None,
    };
    let mut discussions = Vec::new();
    for mut comment in general {
        let verdict = match comment.state.as_deref() {
            // Your own review that you have not sent yet.
            Some("PENDING") => continue,
            Some("APPROVED") => "**Approved these changes**",
            Some("CHANGES_REQUESTED") => "**Requested changes**",
            _ => "",
        };
        comment.body = [verdict, comment.body.trim()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n");
        // A review with only inline comments has nothing to say itself.
        if comment.body.is_empty() {
            continue;
        }
        let note = note(comment, None);
        discussions.push(GitLabDiscussion { id: format!("comment-{}", note.id), individual_note: true, notes: vec![note] });
    }
    for thread in threads.all {
        complete &= !thread.comments.as_ref().and_then(|list| list.page_info.as_ref()).is_some_and(|page| page.has_next_page);
        let mut notes: Vec<_> =
            items(thread.comments).into_iter().map(|comment| note(comment, Some(thread.is_resolved))).collect();
        let Some(first) = notes.first_mut() else { continue };
        let old_side = thread.diff_side.as_deref() == Some("LEFT");
        // An outdated thread has no line, and its original one may now hold other code.
        first.position = Some(GitLabDiscussionPosition {
            old_path: Some(thread.path.clone()),
            new_path: Some(thread.path),
            old_line: thread.line.filter(|_| old_side),
            new_line: thread.line.filter(|_| !old_side),
        });
        discussions.push(GitLabDiscussion { id: format!("thread-{}", first.id), individual_note: false, notes });
    }
    let notes = discussions
        .iter()
        .flat_map(|discussion| &discussion.notes)
        .map(|note| GitLabMrNote {
            id: note.id,
            body: note.body.clone(),
            author: note.author.clone(),
            created_at: note.created_at.clone(),
            system: false,
            resolvable: note.resolvable,
            resolved: note.resolved,
        })
        .collect();
    Ok(GitLabMrDetail { mr: pull_request.into(), notes, notes_complete: complete, discussions })
}

pub fn fetch_discussions(server_url: &str, token: &str, path: &str, number: u64) -> Result<Vec<GitLabDiscussion>, String> {
    fetch_pull_request_detail(server_url, token, path, number).map(|detail| detail.discussions)
}

/// GitHub sends no more files or commits of one pull request than this, and does not say so.
const MOST_FILES: usize = 3000;
const MOST_COMMITS: usize = 250;

pub fn fetch_changes(server_url: &str, token: &str, path: &str, number: u64) -> Result<Listing<GitLabMrChange>, String> {
    #[derive(Deserialize)]
    struct File {
        filename: String,
        previous_filename: Option<String>,
        #[serde(default)]
        status: String,
        /// Missing for binary and very large files.
        patch: Option<String>,
        #[serde(default)]
        changes: u64,
    }
    let files = get_pages(server_url, token, &format!("{}/pulls/{number}/files", repo_path(path)), |files: Vec<File>| {
        files
            .into_iter()
            .map(|file| GitLabMrChange {
                old_path: file.previous_filename.unwrap_or_else(|| file.filename.clone()),
                new_path: file.filename,
                new_file: file.status == "added",
                renamed_file: file.status == "renamed",
                deleted_file: file.status == "removed",
                // A binary file has no changed lines.
                too_large: file.patch.is_none() && file.changes > 0,
                collapsed: false,
                diff: file.patch.unwrap_or_default(),
            })
            .collect::<Vec<_>>()
    })?;
    let cut = files.len() >= MOST_FILES;
    Ok(Listing::new(files, cut))
}

pub fn fetch_commit_messages(server_url: &str, token: &str, path: &str, number: u64) -> Result<Listing<String>, String> {
    #[derive(Deserialize)]
    struct Entry {
        commit: Message,
    }
    #[derive(Deserialize)]
    struct Message {
        message: String,
    }
    let messages = get_pages(server_url, token, &format!("{}/pulls/{number}/commits", repo_path(path)), |commits: Vec<Entry>| {
        commits.into_iter().map(|entry| entry.commit.message).collect::<Vec<_>>()
    })?;
    let cut = messages.len() >= MOST_COMMITS;
    Ok(Listing::new(messages, cut))
}

// ---- Actions ----

/// GitHub's status and conclusion as one GitLab status word.
fn run_status(status: Option<&str>, conclusion: Option<&str>) -> String {
    match (status.unwrap_or(""), conclusion) {
        (_, Some("success" | "neutral")) => "success",
        (_, Some("failure" | "timed_out" | "startup_failure")) => "failed",
        (_, Some("cancelled" | "stale")) => "canceled",
        (_, Some("skipped")) => "skipped",
        (_, Some("action_required")) => "action_required",
        ("in_progress", _) => "running",
        ("queued" | "waiting" | "pending" | "requested", _) => "pending",
        _ => "unknown",
    }
    .into()
}

#[derive(Deserialize)]
struct Run {
    id: u64,
    run_number: Option<u64>,
    name: Option<String>,
    #[serde(default)]
    head_sha: String,
    head_branch: Option<String>,
    status: Option<String>,
    conclusion: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
}

impl From<Run> for GitLabPipeline {
    fn from(run: Run) -> Self {
        Self {
            host: GitHost::GitHub,
            workflow: run.name.unwrap_or_default(),
            id: run.id,
            iid: run.run_number,
            sha: run.head_sha,
            ref_name: run.head_branch.unwrap_or_default(),
            status: run_status(run.status.as_deref(), run.conclusion.as_deref()),
            web_url: run.html_url,
            created_at: run.created_at,
            updated_at: run.updated_at,
        }
    }
}

pub fn fetch_run(server_url: &str, token: &str, path: &str, run: u64) -> Result<GitLabPipeline, String> {
    get::<Run>(server_url, token, &format!("{}/actions/runs/{run}", repo_path(path))).map(Into::into)
}

pub fn fetch_runs(server_url: &str, token: &str, path: &str) -> Result<Listing<GitLabPipeline>, String> {
    #[derive(Deserialize)]
    struct Runs {
        workflow_runs: Vec<Run>,
    }
    let (runs, link): (Runs, _) = get_page(server_url, token, &format!("{}/actions/runs?per_page=100", repo_path(path)))?;
    let cut = has_next_page(&link, runs.workflow_runs.len());
    Ok(Listing::new(runs.workflow_runs.into_iter().map(Into::into).collect(), cut))
}

/// Seconds since 1970 for a time such as `2026-12-26T00:32:18Z`, which can have fractions of a second.
fn epoch_seconds(time: &str) -> Option<i64> {
    let shaped = time.len() >= 20
        && time.bytes().zip(*b"0000-00-00T00:00:00").all(|(byte, like)| if like == b'0' { byte.is_ascii_digit() } else { byte == like });
    let fraction = time.get(19..).filter(|_| shaped)?.strip_suffix('Z')?;
    if !fraction.is_empty() && !fraction.strip_prefix('.').is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let number = |range: std::ops::Range<usize>| time.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // Count years from March, so a leap day is the last day of its year.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 719_469;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

pub fn fetch_jobs(server_url: &str, token: &str, path: &str, run: u64) -> Result<Vec<GitLabJob>, String> {
    #[derive(Deserialize)]
    struct Jobs {
        jobs: Vec<Job>,
    }
    #[derive(Deserialize)]
    struct Job {
        id: u64,
        #[serde(default)]
        name: String,
        workflow_name: Option<String>,
        status: Option<String>,
        conclusion: Option<String>,
        started_at: Option<String>,
        completed_at: Option<String>,
        html_url: Option<String>,
    }
    get_pages(server_url, token, &format!("{}/actions/runs/{run}/jobs", repo_path(path)), |page: Jobs| {
        page.jobs
            .into_iter()
            .map(|job| GitLabJob {
                id: job.id,
                name: job.name,
                stage: job.workflow_name.unwrap_or_else(|| "Jobs".into()),
                status: run_status(job.status.as_deref(), job.conclusion.as_deref()),
                duration: job
                    .started_at
                    .zip(job.completed_at)
                    .and_then(|(start, end)| Some((epoch_seconds(&end)? - epoch_seconds(&start)?) as f64)),
                web_url: job.html_url.unwrap_or_default(),
                allow_failure: false,
            })
            .collect()
    })
}

pub fn fetch_job_log(server_url: &str, token: &str, path: &str, job: u64) -> Result<String, String> {
    let (rest, _) = api_urls(server_url)?;
    let (status, body, _) = request(&format!("{rest}/{}/actions/jobs/{job}/logs", repo_path(path)), token, None, true)?;
    match status {
        404 => Err("GitHub has no log for this job. Logs appear when a job finishes.".into()),
        410 => Err("GitHub has deleted this job's log because it is too old.".into()),
        _ => Ok(tidy_log(&check(status, body)?)),
    }
}

/// Removes the time before each line, and the marks GitHub uses to fold groups.
fn tidy_log(raw: &str) -> String {
    let plain = strip_ansi_codes(raw.trim_start_matches('\u{feff}'));
    let lines: Vec<String> = plain
        .lines()
        .map(|line| match line.split_once(' ') {
            Some((time, rest)) if epoch_seconds(time).is_some() => rest,
            _ if epoch_seconds(line).is_some() => "",
            _ => line,
        })
        .filter(|line| *line != "##[endgroup]")
        .map(|line| {
            let marked = [("##[group]", ""), ("##[error]", "Error: "), ("##[warning]", "Warning: ")]
                .into_iter()
                .find_map(|(marker, word)| Some(format!("{word}{}", line.strip_prefix(marker)?)));
            marked.unwrap_or_else(|| line.to_string())
        })
        .collect();
    lines.join("\n")
}

// ---- Issues ----

pub fn fetch_issues(server_url: &str, token: &str, path: &str, state: &str) -> Result<Listing<GitLabIssue>, String> {
    #[derive(Deserialize)]
    struct Found {
        issues: Option<List<Issue>>,
    }
    let states = if state == "closed" { "CLOSED" } else { "OPEN" };
    let text = format!(
        "query($owner: String!, $name: String!) {{ repository(owner: $owner, name: $name) {{ \
         issues(states: {states}, first: 50, orderBy: {{field: UPDATED_AT, direction: DESC}}) {{ {PAGE} nodes {{ {ISSUE} }} }} }} }}"
    );
    let (found, reason) = query::<InRepository<Found>>(server_url, token, &text, repo_variables(path))?;
    let list = found.repository.and_then(|repo| repo.issues).ok_or(reason)?;
    Ok(listing(list))
}

pub fn fetch_issue_detail(server_url: &str, token: &str, path: &str, number: u64) -> Result<GitLabIssueDetail, String> {
    #[derive(Deserialize)]
    struct Found {
        issue: Option<Talk>,
    }
    #[derive(Deserialize)]
    struct Talk {
        talk: Option<List<Comment>>,
        #[serde(flatten)]
        issue: Issue,
    }
    let text = format!(
        "query($owner: String!, $name: String!, $number: Int!, $comments: String) {{ repository(owner: $owner, name: $name) {{ \
         issue(number: $number) {{ {ISSUE} talk: comments(first: 100, after: $comments) {{ {PAGE} nodes {{ {COMMENT} }} }} }} }} }}"
    );
    let mut comments = Paged::new();
    let mut pages = 1..=MAX_PAGES;
    let issue = loop {
        let last = pages.next().is_none_or(|page| page == MAX_PAGES);
        let mut variables = repo_variables(path);
        variables["number"] = json!(number);
        variables["comments"] = json!(comments.after);
        let (found, reason) = query::<InRepository<Found>>(server_url, token, &text, variables)?;
        let talk = found.repository.and_then(|repo| repo.issue).ok_or(reason)?;
        comments.add(talk.talk);
        if last || !comments.more {
            break talk.issue;
        }
    };
    let complete = comments.complete && !comments.more;
    let notes = (1..)
        .zip(comments.all)
        .map(|(id, comment)| GitLabMrNote {
            id,
            body: comment.body,
            author: author(comment.author),
            created_at: comment.created_at,
            system: false,
            resolvable: false,
            resolved: None,
        })
        .collect();
    Ok(GitLabIssueDetail { issue: issue.into(), notes, notes_complete: complete })
}

// ---- Launchpad ----

pub fn fetch_launchpad(server_url: &str, token: &str) -> Result<GitLabLaunchpadData, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Found {
        viewer: Person,
        to_review: Option<List<PullRequest>>,
        created: Option<List<PullRequest>>,
        assigned: Option<List<PullRequest>>,
        assigned_issues: Option<List<Issue>>,
        created_issues: Option<List<Issue>>,
    }
    let search = |name: &str, filter: &str, kind: &str, fields: &str| {
        format!(
            "{name}: search(type: ISSUE, first: 50, query: \"is:open archived:false sort:updated-desc {filter}\") \
             {{ {PAGE} nodes {{ ... on {kind} {{ {fields} }} }} }} "
        )
    };
    let text = format!(
        "query {{ viewer {{ login name }} {}{}{}{}{}}}",
        search("toReview", "is:pr review-requested:@me", "PullRequest", PULL_REQUEST),
        search("created", "is:pr author:@me", "PullRequest", PULL_REQUEST),
        search("assigned", "is:pr assignee:@me", "PullRequest", PULL_REQUEST),
        search("assignedIssues", "is:issue assignee:@me", "Issue", ISSUE),
        search("createdIssues", "is:issue author:@me", "Issue", ISSUE),
    );
    let (found, reason) = query::<Found>(server_url, token, &text, json!({}))?;
    let no_requests = found.to_review.is_none() && found.created.is_none() && found.assigned.is_none();
    if no_requests && found.assigned_issues.is_none() && found.created_issues.is_none() {
        return Err(reason);
    }
    let lists = [found.to_review.is_none(), found.created.is_none(), found.assigned.is_none()];
    let missing = lists.contains(&true) || found.assigned_issues.is_none() || found.created_issues.is_none();
    let requests = [&found.to_review, &found.created, &found.assigned];
    let cut = requests.into_iter().flatten().any(has_more)
        || [&found.assigned_issues, &found.created_issues].into_iter().flatten().any(has_more);
    let problems = [
        missing.then(|| format!("Some GitHub items may be missing. {reason}")),
        cut.then(|| "Only the newest 50 items of a long GitHub list are shown.".into()),
    ];
    let problems: Vec<String> = problems.into_iter().flatten().collect();
    let me = author(Some(found.viewer));
    let requests = |list| items(list).into_iter().map(GitLabMergeRequest::from).collect::<Vec<_>>();
    let mut to_review = requests(found.to_review);
    for request in &mut to_review {
        // A review can be asked of a team you are in, which names the team instead of you.
        if !request.is_reviewer(&me.username) {
            request.reviewers.push(me.clone());
        }
    }
    let issues = |list| items(list).into_iter().map(GitLabIssue::from).collect::<Vec<_>>();
    Ok(GitLabLaunchpadData {
        usernames: vec![(GitHost::GitHub, me.username)],
        problem: (!problems.is_empty()).then(|| problems.join(" ")),
        merge_requests: merge_unique_mrs(vec![to_review, requests(found.created), requests(found.assigned)]),
        issues: merge_unique_issues(vec![issues(found.assigned_issues), issues(found.created_issues)]),
    })
}
