//! Strictly read-only GitLab integration, and the data types it shares with the GitHub client.
//! A type named `GitLab…` with a `host` field can hold something from either service.
//!
//! Safety guarantees:
//! - Only HTTP `GET` requests are ever issued against the configured GitLab API.
//! - Personal Access Tokens (`read_api` scope) are stored in the macOS Keychain,
//!   never serialized into `session.json` or passed as visible CLI arguments.
//! - No network requests are made unless the user explicitly configures a token
//!   or clicks "Test Connection".

use crate::git_host::{GitHost, Listing, ProjectRef};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const DEFAULT_SERVER_URL: &str = "https://gitlab.com";
#[cfg(all(target_os = "macos", not(test)))]
fn keychain_service(host: GitHost) -> &'static str {
    match host {
        GitHost::GitLab => "com.gitscylla.gitlab.readonly",
        GitHost::GitHub => "com.gitscylla.github.readonly",
    }
}
const DEFAULT_TIMEOUT_SECS: u64 = 15;
pub const PROJECT_CACHE_TTL: Duration = Duration::from_secs(300);

fn default_server_url() -> String {
    DEFAULT_SERVER_URL.to_string()
}

pub const DEFAULT_PIPELINE_POLL_SECS: u64 = 30;
pub const ACTIVE_PIPELINE_POLL_SECS: u64 = 15;

fn default_pipeline_poll_secs() -> u64 {
    DEFAULT_PIPELINE_POLL_SECS
}

/// Persisted preferences for one service, GitLab or GitHub (stored in `session.json`).
/// Deliberately omits the Personal Access Token, which lives only in macOS Keychain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitLabConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_server_url")]
    pub server_url: String,
    #[serde(default)]
    pub connected_username: Option<String>,
    #[serde(default)]
    pub connected_name: Option<String>,
    /// Auto-refresh interval in seconds for CI/CD pipelines (`0` = manual only when explicitly configured).
    #[serde(default = "default_pipeline_poll_secs")]
    pub pipeline_poll_secs: u64,
    /// True once the user explicitly chooses a pipeline poll interval (so legacy saved `0` upgrades to 30s).
    #[serde(default)]
    pub pipeline_poll_configured: bool,
    /// Auto-refresh interval in seconds for Merge Requests (`0` = manual only).
    #[serde(default)]
    pub mr_poll_secs: u64,
    /// Auto-refresh interval in seconds for Issues (`0` = manual only).
    #[serde(default)]
    pub issue_poll_secs: u64,
    /// The token is in the Keychain entry of this exact server, not in one for its host name.
    #[serde(default)]
    pub own_token_entry: bool,
}

impl GitLabConfig {
    pub fn github() -> Self {
        Self { server_url: GitHost::GitHub.default_server_url().into(), ..Self::default() }
    }

    /// Effective pipeline polling interval in seconds.
    /// Legacy sessions with untouched `pipeline_poll_secs == 0` default to 30s,
    /// and while any pipeline is still running/pending we poll at most every 15s
    /// (unless the user explicitly selected `Off`).
    pub fn effective_pipeline_poll_secs(&self, has_active_pipelines: bool) -> u64 {
        let base = if self.pipeline_poll_secs == 0 && !self.pipeline_poll_configured {
            DEFAULT_PIPELINE_POLL_SECS
        } else {
            self.pipeline_poll_secs
        };
        if base == 0 {
            0
        } else if has_active_pipelines {
            base.min(ACTIVE_PIPELINE_POLL_SECS)
        } else {
            base
        }
    }
}

impl Default for GitLabConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            server_url: default_server_url(),
            connected_username: None,
            connected_name: None,
            pipeline_poll_secs: DEFAULT_PIPELINE_POLL_SECS,
            pipeline_poll_configured: false,
            mr_poll_secs: 0,
            issue_poll_secs: 0,
            own_token_entry: false,
        }
    }
}

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Authenticated GitLab user returned by `GET /api/v4/user`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabUser {
    pub id: u64,
    pub username: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub web_url: String,
}

/// GitLab project metadata returned by `GET /api/v4/projects/:id`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabProject {
    #[serde(skip)]
    pub host: GitHost,
    pub id: u64,
    pub name: String,
    pub path_with_namespace: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub web_url: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub ssh_url_to_repo: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub http_url_to_repo: String,
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub visibility: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub open_issues_count: Option<u64>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub last_activity_at: String,
}

impl GitLabProject {
    pub fn preferred_clone_url(&self) -> &str {
        if !self.ssh_url_to_repo.trim().is_empty() {
            &self.ssh_url_to_repo
        } else {
            &self.http_url_to_repo
        }
    }

    pub fn last_activity_date(&self) -> &str {
        self.last_activity_at
            .split('T')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("")
    }
}

/// Author or assignee summary embedded in GitLab MR/note responses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct GitLabAuthor {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub username: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
}

impl GitLabAuthor {
    pub fn display_name(&self) -> String {
        if !self.name.trim().is_empty() && !self.username.trim().is_empty() {
            format!("{} (@{})", self.name.trim(), self.username.trim())
        } else if !self.username.trim().is_empty() {
            format!("@{}", self.username.trim())
        } else if !self.name.trim().is_empty() {
            self.name.trim().to_string()
        } else {
            "Unknown".into()
        }
    }
}

/// Cross-project reference metadata returned on global GitLab MR/issue endpoints.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct GitLabReferences {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub short: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub relative: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub full: String,
}

/// Minimal head pipeline summary embedded on GitLab MR responses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct GitLabHeadPipeline {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub status: String,
}

/// Launchpad bucket for a Merge Request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LaunchpadMrBucket {
    NeedsMyReview,
    FailingCi,
    ResolveConflicts,
    ReadyToMerge,
    WaitingForReview,
    Draft,
    Other,
}

impl LaunchpadMrBucket {
    pub const ORDER: [Self; 7] = [
        Self::NeedsMyReview,
        Self::FailingCi,
        Self::ResolveConflicts,
        Self::ReadyToMerge,
        Self::WaitingForReview,
        Self::Draft,
        Self::Other,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::NeedsMyReview => "Needs My Review",
            Self::FailingCi => "Failing CI",
            Self::ResolveConflicts => "Resolve Conflicts",
            Self::ReadyToMerge => "Ready to Merge",
            Self::WaitingForReview => "Waiting for Review",
            Self::Draft => "Draft",
            Self::Other => "Other",
        }
    }

    pub fn accent(self) -> u32 {
        match self {
            Self::ReadyToMerge => 0x56c271,
            Self::FailingCi | Self::ResolveConflicts => 0xf28b82,
            Self::NeedsMyReview => 0xf0b866,
            Self::WaitingForReview => 0x5fa8f5,
            Self::Draft | Self::Other => 0x8f99ad,
        }
    }
}

fn project_path_from_ref_or_url(
    references: Option<&GitLabReferences>,
    web_url: &str,
    marker: char,
) -> String {
    if let Some(full) = references.map(|r| r.full.trim()).filter(|s| !s.is_empty()) {
        if let Some((path, _)) = full.rsplit_once(marker) {
            if !path.is_empty() {
                return path.to_string();
            }
        }
    }
    if let Some((_, rest)) = web_url.split_once("://") {
        if let Some((_, after_host)) = rest.split_once('/') {
            if let Some((proj, _)) = after_host.split_once("/-/") {
                if !proj.is_empty() {
                    return proj.to_string();
                }
            }
        }
    }
    String::new()
}

/// Merge Request summary returned by `GET /api/v4/projects/:id/merge_requests`
/// or `GET /api/v4/merge_requests`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabMergeRequest {
    #[serde(skip)]
    pub host: GitHost,
    /// The source branch is in someone's fork, so a local branch of that name is unrelated.
    #[serde(skip)]
    pub from_fork: bool,
    pub iid: u64,
    #[serde(default)]
    pub project_id: u64,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub state: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub draft: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub work_in_progress: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub web_url: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub source_branch: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub target_branch: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub author: GitLabAuthor,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub assignees: Vec<GitLabAuthor>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub reviewers: Vec<GitLabAuthor>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub labels: Vec<String>,
    #[serde(default)]
    pub detailed_merge_status: Option<String>,
    #[serde(default)]
    pub merge_status: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub user_notes_count: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub updated_at: String,
    #[serde(default)]
    pub sha: Option<String>,
    #[serde(default)]
    pub references: Option<GitLabReferences>,
    #[serde(default)]
    pub head_pipeline: Option<GitLabHeadPipeline>,
}

impl GitLabMergeRequest {
    pub fn is_draft(&self) -> bool {
        self.draft
            || self.work_in_progress
            || self.title.starts_with("Draft:")
            || self.title.starts_with("WIP:")
            || self.detailed_merge_status.as_deref() == Some("draft_status")
    }

    pub fn is_authored_by(&self, username: &str) -> bool {
        let u = username.trim().trim_start_matches('@');
        !u.is_empty() && self.author.username.eq_ignore_ascii_case(u)
    }

    pub fn is_assigned_to(&self, username: &str) -> bool {
        let u = username.trim().trim_start_matches('@');
        if u.is_empty() {
            return false;
        }
        self.assignees
            .iter()
            .any(|a| a.username.eq_ignore_ascii_case(u))
    }

    pub fn is_reviewer(&self, username: &str) -> bool {
        let u = username.trim().trim_start_matches('@');
        if u.is_empty() {
            return false;
        }
        self.reviewers
            .iter()
            .any(|r| r.username.eq_ignore_ascii_case(u))
    }

    pub fn project_path(&self) -> String {
        project_path_from_ref_or_url(self.references.as_ref(), &self.web_url, self.host.sigil())
    }

    pub fn launchpad_key(&self) -> String {
        match self.host {
            GitHost::GitLab => format!("mr:{}:{}", self.project_id, self.iid),
            // GitHub can leave out the number of a repository.
            GitHost::GitHub if self.project_id == 0 => format!("github-pr:{}:{}", self.project_path(), self.iid),
            GitHost::GitHub => format!("github-pr:{}:{}", self.project_id, self.iid),
        }
    }

    /// Its number the way its service writes it: `!12` or `#12`.
    pub fn number(&self) -> String {
        format!("{}{}", self.host.sigil(), self.iid)
    }

    pub fn project_ref(&self) -> ProjectRef {
        ProjectRef { id: self.project_id, path: self.project_path() }
    }

    /// Best-effort HTTPS clone URL derived from `web_url` (e.g. `https://host/group/repo.git`).
    pub fn clone_url_fallback(&self) -> String {
        let after_project = match self.host {
            GitHost::GitLab => "/-/",
            GitHost::GitHub => "/pull/",
        };
        if let Some((base, _)) = self.web_url.split_once(after_project) {
            let trimmed = base.trim_end_matches('/');
            if !trimmed.is_empty() {
                return format!("{trimmed}.git");
            }
        }
        String::new()
    }

    pub fn launchpad_bucket(&self, username: &str) -> LaunchpadMrBucket {
        if self.is_draft() {
            return LaunchpadMrBucket::Draft;
        }
        if self.is_reviewer(username) && !self.is_authored_by(username) {
            return LaunchpadMrBucket::NeedsMyReview;
        }
        if self
            .head_pipeline
            .as_ref()
            .is_some_and(|p| p.status.eq_ignore_ascii_case("failed"))
            || self.detailed_merge_status.as_deref() == Some("ci_must_pass")
        {
            return LaunchpadMrBucket::FailingCi;
        }
        if self.detailed_merge_status.as_deref() == Some("conflict") {
            return LaunchpadMrBucket::ResolveConflicts;
        }
        if self.detailed_merge_status.as_deref() == Some("mergeable")
            || (self.detailed_merge_status.is_none()
                && self.merge_status.as_deref() == Some("can_be_merged"))
        {
            return LaunchpadMrBucket::ReadyToMerge;
        }
        if matches!(
            self.detailed_merge_status.as_deref(),
            Some("not_approved" | "discussions_not_resolved" | "ci_still_running")
        ) {
            return LaunchpadMrBucket::WaitingForReview;
        }
        LaunchpadMrBucket::Other
    }

    pub fn status_label(&self) -> &'static str {
        match self.state.as_str() {
            "merged" => return "Merged",
            "closed" => return "Closed",
            _ => {}
        }
        if self.is_draft() {
            return "Draft";
        }
        if self.host == GitHost::GitHub {
            match self.detailed_merge_status.as_deref() {
                Some("ci_still_running") => return "Checks running",
                Some("ci_must_pass") => return "Checks failed",
                Some("not_approved") => return "Needs review",
                Some("need_rebase") => return "Branch out of date",
                _ => {}
            }
        }
        match self.detailed_merge_status.as_deref() {
            Some("mergeable") => "Ready to merge",
            Some("conflict") => "Has conflicts",
            Some("ci_still_running") => "Pipeline running",
            Some("ci_must_pass") => "Pipeline must pass",
            Some("not_approved") => "Needs approval",
            Some("requested_changes") => "Changes requested",
            Some("discussions_not_resolved") => "Unresolved discussions",
            Some("checking") | Some("unchecked") => "Checking…",
            Some("need_rebase") => "Needs rebase",
            Some("blocked_status") => "Blocked",
            _ => match self.merge_status.as_deref() {
                Some("can_be_merged") => "Ready to merge",
                Some("cannot_be_merged") => "Cannot be merged",
                _ => "Open",
            },
        }
    }
}

/// Inline diff position metadata on a GitLab discussion note.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct GitLabDiscussionPosition {
    #[serde(default)]
    pub old_path: Option<String>,
    #[serde(default)]
    pub new_path: Option<String>,
    #[serde(default)]
    pub old_line: Option<u64>,
    #[serde(default)]
    pub new_line: Option<u64>,
}

impl GitLabDiscussionPosition {
    pub fn location_label(&self) -> Option<String> {
        let path = self
            .new_path
            .as_deref()
            .or(self.old_path.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        match self.new_line.or(self.old_line) {
            Some(line) => Some(format!("{path}:{line}")),
            None => Some(path.to_string()),
        }
    }
}

/// A single note inside a threaded GitLab merge request discussion.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabDiscussionNote {
    pub id: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub body: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub author: GitLabAuthor,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub created_at: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub system: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub resolvable: bool,
    #[serde(default)]
    pub resolved: Option<bool>,
    #[serde(default)]
    pub position: Option<GitLabDiscussionPosition>,
}

/// Threaded discussion returned by `GET /api/v4/projects/:id/merge_requests/:iid/discussions`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabDiscussion {
    pub id: String,
    #[serde(default)]
    pub individual_note: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub notes: Vec<GitLabDiscussionNote>,
}

impl GitLabDiscussion {
    /// Non-system user notes in this discussion thread.
    pub fn user_notes(&self) -> Vec<&GitLabDiscussionNote> {
        self.notes.iter().filter(|n| !n.system).collect()
    }

    pub fn location_label(&self) -> Option<String> {
        self.notes
            .iter()
            .find_map(|n| n.position.as_ref().and_then(GitLabDiscussionPosition::location_label))
    }

    pub fn is_resolvable(&self) -> bool {
        self.notes.iter().any(|n| n.resolvable)
    }

    pub fn is_resolved(&self) -> bool {
        let resolvable: Vec<_> = self.notes.iter().filter(|n| n.resolvable).collect();
        !resolvable.is_empty() && resolvable.iter().all(|n| n.resolved == Some(true))
    }

    pub fn position(&self) -> Option<&GitLabDiscussionPosition> {
        self.notes.iter().find_map(|n| n.position.as_ref())
    }
}

/// Review discussion / comment returned by `GET /api/v4/projects/:id/merge_requests/:iid/notes`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabMrNote {
    pub id: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub body: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub author: GitLabAuthor,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub created_at: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub system: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub resolvable: bool,
    #[serde(default)]
    pub resolved: Option<bool>,
}

/// File diff entry inside `GET /api/v4/projects/:id/merge_requests/:iid/changes`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabMrChange {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub old_path: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub new_path: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub new_file: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub renamed_file: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub deleted_file: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub diff: String,
    /// The service leaves out the patch of a very large file.
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub too_large: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub collapsed: bool,
}

/// Names the files that the service sent without their changes.
pub fn missing_patches(host: GitHost, changes: &Listing<GitLabMrChange>) -> Option<String> {
    let files = missing_files(host, changes).map(|text| format!("{text} The AI did not see the rest."));
    let warnings: Vec<String> = [files, unsent_patches(host, changes)].into_iter().flatten().collect();
    (!warnings.is_empty()).then(|| warnings.join(" "))
}

/// Says when the service left out whole files.
pub fn missing_files(host: GitHost, changes: &Listing<GitLabMrChange>) -> Option<String> {
    changes.cut.then(|| {
        format!("This {} is so large that {} sent only part of it ({} files).", host.request(), host.name(), changes.len())
    })
}

fn unsent_patches(host: GitHost, changes: &[GitLabMrChange]) -> Option<String> {
    let files: Vec<String> = changes.iter().filter(|file| file.diff.trim().is_empty() && (file.too_large || file.collapsed)).map(|file| file.new_path.clone()).collect();
    (!files.is_empty()).then(|| format!("{} did not send the changes of {}, because they are too large, so the AI did not see them.", host.name(), crate::ai::name_some(&files, "file")))
}

#[derive(Deserialize)]
struct GitLabMrChangesEnvelope {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    changes: Vec<GitLabMrChange>,
    /// GitLab left files out, because there are too many changes.
    #[serde(default, deserialize_with = "deserialize_null_default")]
    overflow: bool,
}

/// Merge request overview and discussion for the viewer modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitLabMrDetail {
    pub mr: GitLabMergeRequest,
    pub notes: Vec<GitLabMrNote>,
    pub notes_complete: bool,
    pub discussions: Vec<GitLabDiscussion>,
}

/// Milestone summary embedded in GitLab issue responses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct GitLabMilestone {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub title: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub state: String,
}

/// Issue summary returned by `GET /api/v4/projects/:id/issues`
/// or `GET /api/v4/issues`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabIssue {
    #[serde(skip)]
    pub host: GitHost,
    pub iid: u64,
    #[serde(default)]
    pub project_id: u64,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub state: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub web_url: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub author: GitLabAuthor,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub assignees: Vec<GitLabAuthor>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub labels: Vec<String>,
    #[serde(default)]
    pub milestone: Option<GitLabMilestone>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub user_notes_count: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub updated_at: String,
    #[serde(default)]
    pub references: Option<GitLabReferences>,
}

impl GitLabIssue {
    pub fn is_open(&self) -> bool {
        self.state.eq_ignore_ascii_case("opened")
    }

    pub fn is_authored_by(&self, username: &str) -> bool {
        let u = username.trim().trim_start_matches('@');
        !u.is_empty() && self.author.username.eq_ignore_ascii_case(u)
    }

    pub fn is_assigned_to(&self, username: &str) -> bool {
        let u = username.trim().trim_start_matches('@');
        if u.is_empty() {
            return false;
        }
        self.assignees
            .iter()
            .any(|a| a.username.eq_ignore_ascii_case(u))
    }

    pub fn project_path(&self) -> String {
        project_path_from_ref_or_url(self.references.as_ref(), &self.web_url, '#')
    }

    pub fn launchpad_key(&self) -> String {
        match self.host {
            GitHost::GitLab => format!("issue:{}:{}", self.project_id, self.iid),
            // GitHub can leave out the number of a repository.
            GitHost::GitHub if self.project_id == 0 => format!("github-issue:{}:{}", self.project_path(), self.iid),
            GitHost::GitHub => format!("github-issue:{}:{}", self.project_id, self.iid),
        }
    }

    pub fn project_ref(&self) -> ProjectRef {
        ProjectRef { id: self.project_id, path: self.project_path() }
    }
}

/// Full read-only Issue detail payload for the Issue viewer modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitLabIssueDetail {
    pub issue: GitLabIssue,
    pub notes: Vec<GitLabMrNote>,
    pub notes_complete: bool,
}

/// CI/CD Pipeline summary returned by `GET /api/v4/projects/:id/pipelines`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabPipeline {
    #[serde(skip)]
    pub host: GitHost,
    /// GitHub runs several workflows for one commit. Empty for GitLab.
    #[serde(skip)]
    pub workflow: String,
    pub id: u64,
    #[serde(default)]
    pub iid: Option<u64>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub sha: String,
    #[serde(default, rename = "ref", deserialize_with = "deserialize_null_default")]
    pub ref_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub status: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub web_url: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub created_at: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub updated_at: String,
}

impl GitLabPipeline {
    /// Returns `(symbol, human_label, fg_color, bg_color)` for this pipeline status.
    pub fn status_display(&self) -> (&'static str, &'static str, u32, u32) {
        pipeline_status_display(&self.status)
    }

    pub fn title(&self) -> String {
        match (self.host, self.iid) {
            (GitHost::GitHub, Some(number)) => format!("{} #{number}", self.workflow),
            (GitHost::GitHub, None) => self.workflow.clone(),
            (GitHost::GitLab, _) => format!("Pipeline #{}", self.id),
        }
    }
}

/// What to show for a commit: every GitLab pipeline, or the newest run of each GitHub workflow.
pub fn shown_pipelines(pipelines: &[GitLabPipeline]) -> Vec<GitLabPipeline> {
    let mut shown: Vec<GitLabPipeline> = Vec::new();
    for pipeline in pipelines {
        let same = shown.iter_mut().find(|p| p.host == GitHost::GitHub && p.workflow == pipeline.workflow);
        match same {
            Some(older) if older.id < pipeline.id => *older = pipeline.clone(),
            Some(_) => {}
            None => shown.push(pipeline.clone()),
        }
    }
    shown
}

/// The one that says most about a commit. GitLab's newest pipeline covers everything. GitHub's
/// workflows are separate, so a failed or unfinished one must not hide behind one that passed.
pub fn main_pipeline(pipelines: &[GitLabPipeline]) -> Option<GitLabPipeline> {
    let shown = shown_pipelines(pipelines);
    if shown.first()?.host == GitHost::GitLab {
        // Not the last one to change: that can be an old one that someone tried again.
        return shown.into_iter().max_by_key(|pipeline| pipeline.id);
    }
    shown.into_iter().min_by_key(|pipeline| match pipeline.status.as_str() {
        "failed" => 0,
        "action_required" => 1,
        "running" | "pending" => 2,
        "canceled" => 3,
        "success" => 4,
        _ => 5,
    })
}

/// Nothing changes until someone does something. A manual pipeline waits for a person.
pub fn ci_status_is_finished(status: &str) -> bool {
    matches!(status, "success" | "failed" | "canceled" | "skipped" | "action_required" | "manual")
}

/// The job itself is over. Trying again makes a new job, but a manual or skipped one can still start.
pub fn job_has_run(status: &str) -> bool {
    matches!(status, "success" | "failed" | "canceled")
}

/// Shared status badge styling for pipelines and jobs.
pub fn pipeline_status_display(status: &str) -> (&'static str, &'static str, u32, u32) {
    match status {
        "success" => ("✓", "Passed", 0xd8f5dc, 0x224634),
        "failed" => ("✕", "Failed", 0xffd2d2, 0x4a2228),
        "running" => ("●", "Running", 0x9cd6ff, 0x1e354d),
        "pending" | "waiting_for_resource" | "preparing" => ("◔", "Pending", 0xf7d794, 0x3d331d),
        "canceled" => ("⊘", "Canceled", 0xc4cad6, 0x2e333d),
        "skipped" => ("»", "Skipped", 0x9ba3b4, 0x272c35),
        "manual" => ("▶", "Manual", 0xd0e2ff, 0x263244),
        "action_required" => ("!", "Needs approval", 0xf7d794, 0x3d331d),
        "created" => ("○", "Created", 0x9ba3b4, 0x272c35),
        _ => ("•", "Unknown", 0x9ba3b4, 0x272c35),
    }
}

/// CI/CD Job summary returned by `GET /api/v4/projects/:id/pipelines/:pipeline_id/jobs`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct GitLabJob {
    pub id: u64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub stage: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub status: String,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub web_url: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub allow_failure: bool,
}

impl GitLabJob {
    pub fn status_display(&self) -> (&'static str, &'static str, u32, u32) {
        pipeline_status_display(&self.status)
    }

    pub fn formatted_duration(&self) -> String {
        format_duration_secs(self.duration)
    }
}

pub fn format_duration_secs(duration: Option<f64>) -> String {
    let Some(secs) = duration else {
        return "—".into();
    };
    if !secs.is_finite() || secs < 0.0 {
        return "—".into();
    }
    let total = secs.round() as u64;
    if total < 60 {
        format!("{total}s")
    } else if total < 3600 {
        format!("{}m {:02}s", total / 60, total % 60)
    } else {
        format!("{}h {:02}m", total / 3600, (total % 3600) / 60)
    }
}

/// Strip ANSI escape sequences from raw GitLab CI job logs for readable plain-text display.
pub fn strip_ansi_codes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some('(' | ')' | '*' | '+') => {
                    // 3-byte charset designator (e.g. ESC ( B)
                    chars.next();
                    chars.next();
                }
                Some(_) => {
                    // 2-byte ESC sequence (e.g. ESC =, ESC >, ESC M)
                    chars.next();
                }
                None => {}
            }
        } else if ch != '\r' {
            out.push(ch);
        }
    }
    out
}

/// A local Git remote that matches a configured server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedRemote {
    pub host: GitHost,
    pub remote_name: String,
    pub project_path: String,
}

/// Runtime state of GitLab project detection for the currently open repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum GitLabRepoState {
    #[default]
    NotConfigured,
    NoMatchingRemote,
    Detecting(DetectedRemote),
    Connected {
        remote: DetectedRemote,
        project: Box<GitLabProject>,
    },
    Error {
        remote: DetectedRemote,
        message: String,
    },
}

/// Simple in-memory TTL cache for fetched GitLab projects.
#[derive(Default)]
pub struct GitLabProjectCache {
    entries: HashMap<(String, String), (Instant, GitLabProject)>,
}

impl GitLabProjectCache {
    pub fn get(&self, server_url: &str, project_path: &str, ttl: Duration) -> Option<GitLabProject> {
        let key = (Self::server_key(server_url), project_path.to_lowercase());
        self.entries.get(&key).and_then(|(ts, project)| {
            if ts.elapsed() < ttl {
                Some(project.clone())
            } else {
                None
            }
        })
    }

    pub fn insert(&mut self, server_url: &str, project_path: &str, project: GitLabProject) {
        let key = (Self::server_key(server_url), project_path.to_lowercase());
        self.entries.insert(key, (Instant::now(), project));
    }

    fn server_key(server_url: &str) -> String {
        server_url.trim().trim_end_matches('/').to_lowercase()
    }

    pub fn forget_server(&mut self, server_url: &str) {
        let server = Self::server_key(server_url);
        self.entries.retain(|(url, _), _| *url != server);
    }
}

/// Normalize a user-supplied GitLab server URL (e.g. `gitlab.example.com/` -> `https://gitlab.example.com`).
/// Accepts both `https://` and `http://` (for local/LAN self-hosted GitLab instances).
pub fn normalize_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(DEFAULT_SERVER_URL.to_string());
    }
    let with_scheme = if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let rest = with_scheme
        .strip_prefix("https://")
        .or_else(|| with_scheme.strip_prefix("http://"))
        .ok_or_else(|| "Server URL must start with https:// or http://".to_string())?;
    let host_port = rest.split('/').next().unwrap_or("").trim();
    if host_port.is_empty() || host_port.contains(char::is_whitespace) {
        return Err("Enter a valid GitLab server URL (for example https://gitlab.com)".into());
    }
    Ok(with_scheme)
}

/// Extract a lowercase hostname (without userinfo or port) from a URL or Git remote.
pub fn extract_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
        .or_else(|| trimmed.strip_prefix("git://"))
    {
        let authority = rest.split('/').next()?;
        let host_port = authority.rsplit('@').next()?;
        let host = if host_port.starts_with('[') {
            host_port.split(']').next()?.trim_start_matches('[')
        } else {
            host_port.split(':').next()?
        };
        let host = host.trim().to_ascii_lowercase();
        if host.is_empty() {
            None
        } else {
            Some(host)
        }
    } else if let Some((left, _right)) = trimmed.split_once(':') {
        // SCP-like SSH syntax: git@gitlab.com:group/repo.git
        if left.contains('/') {
            return None;
        }
        let host = left.rsplit('@').next()?.trim().to_ascii_lowercase();
        if host.is_empty() {
            None
        } else {
            Some(host)
        }
    } else {
        None
    }
}

/// Parse a Git remote URL (SSH or HTTPS) into `(host, project_path)` where `project_path`
/// preserves nested GitLab subgroups (e.g. `group/subgroup/repo`).
pub fn parse_remote_host_and_path(remote_url: &str) -> Option<(String, String)> {
    let trimmed = remote_url.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.starts_with('.') {
        return None;
    }

    let (host, raw_path) = if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
        .or_else(|| trimmed.strip_prefix("git://"))
    {
        let (authority, path) = rest.split_once('/')?;
        let host_port = authority.rsplit('@').next()?;
        let host = if host_port.starts_with('[') {
            host_port.split(']').next()?.trim_start_matches('[')
        } else {
            host_port.split(':').next()?
        };
        (host.trim().to_ascii_lowercase(), path)
    } else if let Some((left, path)) = trimmed.split_once(':') {
        if left.contains('/') {
            return None;
        }
        let host = left.rsplit('@').next()?.trim().to_ascii_lowercase();
        (host, path)
    } else {
        return None;
    };

    let clean_path = raw_path
        .trim_start_matches('/')
        .trim_end_matches('/')
        .strip_suffix(".git")
        .unwrap_or(raw_path.trim_start_matches('/').trim_end_matches('/'))
        .trim_end_matches('/');

    if host.is_empty() || !clean_path.contains('/') {
        return None;
    }
    Some((host, clean_path.to_string()))
}

/// Resolve an SSH `Host` alias to its `HostName` from an OpenSSH config file body.
pub fn resolve_ssh_hostname_from_config(alias: &str, config_text: &str) -> Option<String> {
    let target = alias.trim().to_ascii_lowercase();
    if target.is_empty() {
        return None;
    }
    let mut in_matching_host = false;
    for raw_line in config_text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let key = parts.next()?.to_ascii_lowercase();
        if key == "host" {
            in_matching_host = parts.any(|pattern| {
                let p = pattern.trim().to_ascii_lowercase();
                p == target
            });
        } else if in_matching_host && key == "hostname" {
            if let Some(val) = parts.next() {
                let host = val.trim().trim_matches('"').to_ascii_lowercase();
                if !host.is_empty() {
                    return Some(host);
                }
            }
        }
    }
    None
}

fn resolve_ssh_hostname(alias: &str) -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    let path = std::path::Path::new(&home).join(".ssh").join("config");
    let text = std::fs::read_to_string(path).ok()?;
    resolve_ssh_hostname_from_config(alias, &text)
}

/// Parse lines from `git remote -v` (e.g. `"origin\tgit@gitlab.com:team/app.git (fetch)"`)
/// into deduplicated `(remote_name, remote_url)` pairs, preferring `(fetch)` entries.
pub fn parse_git_remote_v_lines(lines: &[String]) -> Vec<(String, String)> {
    let mut fetch_entries: Vec<(String, String)> = Vec::new();
    let mut other_entries: Vec<(String, String)> = Vec::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((name, rest)) = trimmed
            .split_once('\t')
            .or_else(|| trimmed.split_once(char::is_whitespace))
        else {
            continue;
        };
        let name = name.trim();
        let rest = rest.trim();
        if name.is_empty() || rest.is_empty() {
            continue;
        }
        if let Some(url) = rest.strip_suffix("(fetch)") {
            let url = url.trim();
            if !url.is_empty() && !fetch_entries.iter().any(|(n, _)| n == name) {
                fetch_entries.push((name.to_string(), url.to_string()));
            }
        } else {
            let url = rest.strip_suffix("(push)").unwrap_or(rest).trim();
            if !url.is_empty() && !other_entries.iter().any(|(n, _)| n == name) {
                other_entries.push((name.to_string(), url.to_string()));
            }
        }
    }
    for (name, url) in other_entries {
        if !fetch_entries.iter().any(|(n, _)| n == &name) {
            fetch_entries.push((name, url));
        }
    }
    fetch_entries
}

/// Open a GitLab web URL in the default browser after validating it uses `http://` or `https://`.
pub fn open_web_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Refused to open invalid web URL".into());
    }
    crate::platform::open_url(trimmed).map_err(|e| format!("Failed to open browser: {e}"))?;
    Ok(())
}

/// Extract any relative base path from a normalized server URL (e.g. `https://host/gitlab` -> `Some("gitlab")`).
fn server_base_path(normalized_server_url: &str) -> Option<&str> {
    let rest = normalized_server_url
        .strip_prefix("https://")
        .or_else(|| normalized_server_url.strip_prefix("http://"))?;
    let (_, path) = rest.split_once('/')?;
    let trimmed = path.trim_matches('/');
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Find the best local Git remote that points to the configured GitLab server.
/// Matches across schemes (e.g. SSH remote with HTTP or HTTPS GitLab server URL),
/// strips any relative server base path (e.g. `/gitlab`), resolves `~/.ssh/config`
/// `HostName` aliases, and prefers `origin` when multiple remotes match.
pub fn detect_matching_remote(
    service: GitHost,
    remotes: &[(String, String)],
    server_url: &str,
) -> Option<DetectedRemote> {
    let normalized = service.normalize_server_url(server_url).ok()?;
    let target_host = extract_host(&normalized)?;
    let base_path = server_base_path(&normalized);
    let mut fallback: Option<DetectedRemote> = None;

    for (name, url) in remotes {
        if let Some((host, mut project_path)) = parse_remote_host_and_path(url) {
            let matches_host = host == target_host
                // GitHub's way to use SSH where port 22 is blocked.
                || (host == "ssh.github.com" && target_host == "github.com")
                || resolve_ssh_hostname(&host)
                    .map(|resolved| resolved == target_host)
                    .unwrap_or(false);
            if matches_host {
                if let Some(bp) = base_path {
                    let prefix = format!("{bp}/");
                    if project_path.len() > prefix.len()
                        && project_path
                            .as_bytes()
                            .get(..prefix.len())
                            .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
                    {
                        project_path = project_path[prefix.len()..].to_string();
                    }
                }
                let matched = DetectedRemote {
                    host: service,
                    remote_name: name.clone(),
                    project_path,
                };
                if name == "origin" {
                    return Some(matched);
                }
                if fallback.is_none() {
                    fallback = Some(matched);
                }
            }
        }
    }
    fallback
}

/// Percent-encode a GitLab `namespace/project` path for `/api/v4/projects/:id`.
pub fn percent_encode_project_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() * 2);
    for b in path.bytes() {
        let is_unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The Keychain entry of a server. Servers can share a host and differ in scheme, port or path, and
/// each must get only its own token. An ordinary `https://host` keeps the entry it always had.
fn keychain_account(host: GitHost, server_url: &str) -> Result<String, String> {
    let url = host.normalize_server_url(server_url)?;
    let name = extract_host(&url).ok_or_else(|| format!("Could not determine {} server host", host.name()))?;
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", &url));
    let (server, path) = rest.split_once('/').unwrap_or((rest, ""));
    let server = server.rsplit('@').next().unwrap_or(server).to_ascii_lowercase();
    let server = server.strip_suffix(if scheme == "http" { ":80" } else { ":443" }).unwrap_or(&server);
    let path = path.trim_matches('/');
    if scheme == "https" && path.is_empty() && server.trim_matches(['[', ']']) == name {
        return Ok(name);
    }
    Ok(format!("{scheme}://{server}/{path}").trim_end_matches('/').to_string())
}

/// Tokens used to be kept by host name alone. Moves the one for this server to its own entry, and
/// says whether there was one to move.
pub fn move_old_token(host: GitHost, server_url: &str) -> Result<bool, String> {
    let account = keychain_account(host, server_url)?;
    let old = extract_host(&host.normalize_server_url(server_url)?).unwrap_or_default();
    if old == account || keychain::load(host, &account)?.is_some() {
        return Ok(false);
    }
    let Some(token) = keychain::load(host, &old)? else {
        return Ok(false);
    };
    keychain::save(host, &account, &token)?;
    keychain::delete(host, &old)?;
    Ok(true)
}

/// Save a Personal Access Token to the macOS Keychain. An empty one removes the saved one.
pub fn save_token_keychain(host: GitHost, server_url: &str, token: &str) -> Result<(), String> {
    let account = keychain_account(host, server_url)?;
    match token.trim() {
        "" => keychain::delete(host, &account),
        token => keychain::save(host, &account, token),
    }
}

/// Load a previously saved token from the macOS Keychain.
pub fn load_token_keychain(host: GitHost, server_url: &str) -> Result<Option<String>, String> {
    keychain::load(host, &keychain_account(host, server_url)?)
}

/// Delete a saved token from the macOS Keychain.
pub fn delete_token_keychain(host: GitHost, server_url: &str) -> Result<(), String> {
    keychain::delete(host, &keychain_account(host, server_url)?)
}

#[cfg(target_os = "macos")]
fn escape_security_arg(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => {}
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[cfg(all(target_os = "macos", not(test)))]
mod keychain {
    use super::*;

    /// Uses `security -i` via stdin so the token is never exposed in process arguments.
    pub fn save(host: GitHost, account: &str, token: &str) -> Result<(), String> {
        let cmd_line = format!(
            "add-generic-password -U -s {} -a {} -w {}\n",
            escape_security_arg(keychain_service(host)),
            escape_security_arg(account),
            escape_security_arg(token),
        );
        let mut child = Command::new("/usr/bin/security")
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to access macOS Keychain: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(cmd_line.as_bytes())
                .map_err(|e| format!("Failed to write to macOS Keychain: {e}"))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|e| format!("Failed waiting for macOS Keychain: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                format!("Could not save {} token to macOS Keychain", host.name())
            } else {
                format!("Keychain error: {stderr}")
            });
        }
        Ok(())
    }

    pub fn load(host: GitHost, account: &str) -> Result<Option<String>, String> {
        let output = Command::new("/usr/bin/security")
            .args([
                "find-generic-password",
                "-s",
                keychain_service(host),
                "-a",
                account,
                "-w",
            ])
            .output()
            .map_err(|e| format!("Failed to read macOS Keychain: {e}"))?;
        if output.status.success() {
            let token = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if token.is_empty() {
                Ok(None)
            } else {
                Ok(Some(token))
            }
        } else {
            // Exit code 44 means item not found in Keychain.
            let code = output.status.code().unwrap_or(-1);
            if code == 44 {
                Ok(None)
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                if stderr.contains("could not be found") {
                    Ok(None)
                } else {
                    Err(if stderr.is_empty() {
                        format!("Could not read {} token from macOS Keychain", host.name())
                    } else {
                        format!("Keychain error: {stderr}")
                    })
                }
            }
        }
    }

    pub fn delete(host: GitHost, account: &str) -> Result<(), String> {
        let output = Command::new("/usr/bin/security")
            .args([
                "delete-generic-password",
                "-s",
                keychain_service(host),
                "-a",
                account,
            ])
            .output()
            .map_err(|e| format!("Failed to access macOS Keychain: {e}"))?;
        if output.status.success() {
            return Ok(());
        }
        let code = output.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if code == 44 || stderr.contains("could not be found") {
            Ok(())
        } else {
            Err(if stderr.is_empty() {
                format!("Could not remove {} token from macOS Keychain", host.name())
            } else {
                format!("Keychain error: {stderr}")
            })
        }
    }
}

#[cfg(not(any(target_os = "macos", test)))]
mod keychain {
    use super::GitHost;

    pub fn save(_: GitHost, _: &str, _: &str) -> Result<(), String> {
        Err("Keychain storage is only supported on macOS".into())
    }

    pub fn load(_: GitHost, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    pub fn delete(_: GitHost, _: &str) -> Result<(), String> {
        Ok(())
    }
}

/// Tests keep tokens in memory, so they never read or change the real Keychain.
#[cfg(test)]
pub(crate) mod keychain {
    use super::GitHost;
    use std::collections::HashMap;
    use std::sync::Mutex;

    static TOKENS: Mutex<Option<HashMap<(GitHost, String), String>>> = Mutex::new(None);

    pub fn save(host: GitHost, account: &str, token: &str) -> Result<(), String> {
        TOKENS.lock().unwrap().get_or_insert_default().insert((host, account.into()), token.into());
        Ok(())
    }

    pub fn load(host: GitHost, account: &str) -> Result<Option<String>, String> {
        Ok(TOKENS.lock().unwrap().get_or_insert_default().get(&(host, account.into())).cloned())
    }

    pub fn delete(host: GitHost, account: &str) -> Result<(), String> {
        TOKENS.lock().unwrap().get_or_insert_default().remove(&(host, account.into()));
        Ok(())
    }
}

/// Runs one request and returns its HTTP status, its body, and its `Link` header. `config` goes to curl's standard input,
/// so a token in it never appears in `ps`.
pub(crate) fn curl(host: GitHost, url: &str, config: &str) -> Result<(u16, String, String), String> {
    let name = host.name();
    let mut child = Command::new("curl")
        .args([
            "-sS",
            "-g",
            "--max-time",
            &DEFAULT_TIMEOUT_SECS.to_string(),
            "--write-out",
            "\n%header{link}\n%{http_code}",
            "-K",
            "-",
            "--",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to run curl for {name} request: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(config.as_bytes())
            .map_err(|e| format!("Failed to send headers to curl: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("{name} request failed: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("Could not reach {name} server")
        } else {
            format!("{name} connection error: {stderr}")
        });
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let (body, status_str) = match raw.rsplit_once('\n') {
        Some((b, code)) => (b, code.trim()),
        None => ("", raw.trim()),
    };
    let status: u16 = status_str.parse().unwrap_or(0);
    let (body, link) = body.rsplit_once('\n').unwrap_or((body, ""));
    Ok((status, body.to_string(), link.to_string()))
}

/// Whether a page of `count` items has another one after it. The `Link` header says so. Without
/// it, a full page may have one.
pub(crate) fn has_next_page(link: &str, count: usize) -> bool {
    let named = |name: &str| link.contains(&format!("rel=\"{name}\""));
    named("next") || !(named("first") || named("prev") || named("last")) && count >= 100
}

/// Strictly read-only HTTP GET helper using `curl -K -` so the token never appears in `ps`.
fn gitlab_get_raw(url: &str, token: &str, accept: &str) -> Result<String, String> {
    gitlab_request(url, token, accept).map(|(body, _)| body)
}

/// Returns the body and the `Link` header.
fn gitlab_request(url: &str, token: &str, accept: &str) -> Result<(String, String), String> {
    let token: String = token.trim().chars().filter(|c| !c.is_control()).collect();
    if token.is_empty() {
        return Err("No GitLab Personal Access Token configured".into());
    }
    let escaped_token = token.replace('\\', "\\\\").replace('"', "\\\"");
    let config_stdin = format!(
        "request = \"GET\"\nheader = \"PRIVATE-TOKEN: {escaped_token}\"\nheader = \"Accept: {accept}\"\n"
    );

    let (status, body, link) = curl(GitHost::GitLab, url, &config_stdin)?;
    match status {
        200..=299 => Ok((body, link)),
        301 | 302 | 307 | 308 => Err(format!(
            "GitLab redirected the request (HTTP {status}). Check whether your Server URL should use https:// or a different base path."
        )),
        401 => Err("GitLab rejected the token (401 Unauthorized). Check that your Personal Access Token is valid and not expired.".into()),
        403 => Err("GitLab denied access (403 Forbidden). Make sure your token has the `read_api` scope.".into()),
        404 => Err("GitLab project or endpoint not found (404). Verify the server URL and project access.".into()),
        _ => {
            let snippet: String = body.trim().chars().take(160).collect();
            if snippet.is_empty() {
                Err(format!("GitLab returned HTTP {status}"))
            } else {
                Err(format!("GitLab returned HTTP {status}: {snippet}"))
            }
        }
    }
}

fn gitlab_get_json(url: &str, token: &str) -> Result<String, String> {
    gitlab_get_raw(url, token, "application/json")
}

/// More pages than any one item has, in case a server never says that it is done.
const MAX_PAGES: usize = if cfg!(test) { 5 } else { 100 };
/// How many pages of a list that can grow without end are loaded. The screens say so.
const LIST_PAGES: usize = 5;
const LIST_LIMIT: usize = LIST_PAGES * 100;

struct Pages<T> {
    items: Vec<T>,
    /// Why the rest is missing.
    error: Option<String>,
    /// There was more than the most pages allowed.
    more: bool,
}

impl<T> Pages<T> {
    fn is_complete(&self) -> bool {
        self.error.is_none() && !self.more
    }

    /// Everything, or an error.
    fn all(self) -> Result<Vec<T>, String> {
        if self.more {
            return Err("GitLab sent more pages than expected, so the list could not be completed.".into());
        }
        self.error.map_or(Ok(self.items), Err)
    }

    /// As much as was allowed, or an error if a request failed. `unique` removes what is there
    /// twice, because an item can move to the next page while the pages load.
    fn first(self, unique: impl FnOnce(Vec<T>) -> Vec<T>) -> Result<Listing<T>, String> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(Listing::new(unique(self.items), self.more)),
        }
    }
}

/// Collects the pages of a list, up to `most`.
fn get_pages<T>(url: &str, token: &str, most: usize, parse: fn(&str) -> Result<Vec<T>, String>) -> Pages<T> {
    let mut pages = Pages { items: Vec::new(), error: None, more: false };
    let start = if url.contains('?') { '&' } else { '?' };
    for page in 1..=most {
        let answer = gitlab_request(&format!("{url}{start}per_page=100&page={page}"), token, "application/json");
        match answer.and_then(|(body, link)| Ok((parse(&body)?, link))) {
            Ok((batch, link)) => {
                pages.more = has_next_page(&link, batch.len());
                pages.items.extend(batch);
                if !pages.more {
                    return pages;
                }
            }
            Err(error) => {
                pages.error = Some(error);
                pages.more = false;
                return pages;
            }
        }
    }
    pages
}

/// Parse `/api/v4/user` JSON response.
pub fn parse_user_json(body: &str) -> Result<GitLabUser, String> {
    serde_json::from_str::<GitLabUser>(body)
        .map_err(|e| format!("Unexpected GitLab user response: {e}"))
}

/// Parse `/api/v4/projects/:id` JSON response.
pub fn parse_project_json(body: &str) -> Result<GitLabProject, String> {
    serde_json::from_str::<GitLabProject>(body)
        .map_err(|e| format!("Unexpected GitLab project response: {e}"))
}

/// Verify credentials via read-only `GET /api/v4/user`.
pub fn fetch_current_user(server_url: &str, token: &str) -> Result<GitLabUser, String> {
    let base = normalize_server_url(server_url)?;
    let url = format!("{base}/api/v4/user");
    let body = gitlab_get_json(&url, token)?;
    parse_user_json(&body)
}

/// Fetch project metadata via read-only `GET /api/v4/projects/{encoded_path}`.
pub fn fetch_project(
    server_url: &str,
    token: &str,
    project_path: &str,
) -> Result<GitLabProject, String> {
    let base = normalize_server_url(server_url)?;
    let encoded = percent_encode_project_path(project_path);
    let url = format!("{base}/api/v4/projects/{encoded}");
    let body = gitlab_get_json(&url, token)?;
    parse_project_json(&body)
}

#[derive(Deserialize)]
struct MergeRequestAnswer {
    #[serde(flatten)]
    mr: GitLabMergeRequest,
    /// Empty when the fork has been deleted.
    #[serde(default)]
    source_project_id: Option<u64>,
    #[serde(default)]
    target_project_id: Option<u64>,
}

impl From<MergeRequestAnswer> for GitLabMergeRequest {
    fn from(answer: MergeRequestAnswer) -> Self {
        let from_fork = answer.target_project_id.is_some() && answer.source_project_id != answer.target_project_id;
        Self { from_fork, ..answer.mr }
    }
}

/// Parse `/api/v4/projects/:id/merge_requests` JSON response.
pub fn parse_merge_requests_json(body: &str) -> Result<Vec<GitLabMergeRequest>, String> {
    serde_json::from_str::<Vec<MergeRequestAnswer>>(body)
        .map(|list| list.into_iter().map(Into::into).collect())
        .map_err(|e| format!("Unexpected GitLab merge requests response: {e}"))
}

/// Parse `/api/v4/projects/:id/merge_requests/:iid` JSON response.
pub fn parse_merge_request_json(body: &str) -> Result<GitLabMergeRequest, String> {
    serde_json::from_str::<MergeRequestAnswer>(body)
        .map(Into::into)
        .map_err(|e| format!("Unexpected GitLab merge request response: {e}"))
}

/// Parse `/api/v4/projects/:id/merge_requests/:iid/notes` JSON response.
pub fn parse_mr_notes_json(body: &str) -> Result<Vec<GitLabMrNote>, String> {
    serde_json::from_str::<Vec<GitLabMrNote>>(body)
        .map_err(|e| format!("Unexpected GitLab merge request notes response: {e}"))
}

/// Parse `/api/v4/projects/:id/merge_requests/:iid/changes` JSON response.
pub fn parse_mr_changes_json(body: &str) -> Result<Listing<GitLabMrChange>, String> {
    serde_json::from_str::<GitLabMrChangesEnvelope>(body)
        .map(|env| Listing::new(env.changes, env.overflow))
        .map_err(|e| format!("Unexpected GitLab merge request changes response: {e}"))
}

/// Fetch open Merge Requests via read-only `GET /api/v4/projects/:id/merge_requests`.
pub fn fetch_merge_requests(
    server_url: &str,
    token: &str,
    project_id: u64,
) -> Result<Listing<GitLabMergeRequest>, String> {
    let base = normalize_server_url(server_url)?;
    let url = format!(
        "{base}/api/v4/projects/{project_id}/merge_requests?state=opened&order_by=updated_at&sort=desc"
    );
    get_pages(&url, token, LIST_PAGES, parse_merge_requests_json).first(|items| merge_unique_mrs(vec![items]))
}

/// Fetch the merge request overview and discussion.
pub fn fetch_merge_request_detail(
    server_url: &str,
    token: &str,
    project_id: u64,
    mr_iid: u64,
) -> Result<GitLabMrDetail, String> {
    let base = normalize_server_url(server_url)?;
    let mr_url = format!("{base}/api/v4/projects/{project_id}/merge_requests/{mr_iid}");
    let mr = parse_merge_request_json(&gitlab_get_json(&mr_url, token)?)?;
    let found = get_discussions(&base, token, project_id, mr_iid);
    if found.items.is_empty() && found.error.is_some() {
        // Plain comments are better than nothing.
        let url = format!("{mr_url}/notes?sort=asc&activity_filter=only_comments");
        let found = get_pages(&url, token, MAX_PAGES, parse_mr_notes_json);
        return Ok(GitLabMrDetail { mr, notes_complete: found.is_complete(), notes: found.items, discussions: Vec::new() });
    }
    let notes_complete = found.is_complete();
    let discussions = with_comments(found.items);
    let notes = discussions
        .iter()
        .flat_map(|discussion| &discussion.notes)
        .map(|note| GitLabMrNote {
            id: note.id,
            body: note.body.clone(),
            author: note.author.clone(),
            created_at: note.created_at.clone(),
            system: note.system,
            resolvable: note.resolvable,
            resolved: note.resolved,
        })
        .collect();
    Ok(GitLabMrDetail { mr, notes, notes_complete, discussions })
}

fn get_discussions(base: &str, token: &str, project_id: u64, mr_iid: u64) -> Pages<GitLabDiscussion> {
    let url = format!("{base}/api/v4/projects/{project_id}/merge_requests/{mr_iid}/discussions");
    get_pages(&url, token, MAX_PAGES, parse_discussions_json)
}

/// Leaves out the ones that only record an event.
fn with_comments(discussions: Vec<GitLabDiscussion>) -> Vec<GitLabDiscussion> {
    discussions.into_iter().filter(|discussion| !discussion.user_notes().is_empty()).collect()
}

/// Collect commit messages for the explanation, including the body of each commit.
pub fn fetch_mr_commit_messages(
    server_url: &str,
    token: &str,
    project_id: u64,
    mr_iid: u64,
) -> Result<Listing<String>, String> {
    #[derive(Deserialize)]
    struct Commit {
        message: String,
    }

    let base = normalize_server_url(server_url)?;
    let url = format!("{base}/api/v4/projects/{project_id}/merge_requests/{mr_iid}/commits");
    let commits = get_pages(&url, token, MAX_PAGES, |body| {
        serde_json::from_str::<Vec<Commit>>(body).map_err(|e| format!("Unexpected GitLab commit response: {e}"))
    });
    Ok(Listing::new(commits.all()?.into_iter().map(|commit| commit.message).collect(), false))
}

/// Fetch file changes only when the viewer or local reviewer needs them.
pub fn fetch_merge_request_changes(
    server_url: &str,
    token: &str,
    project_id: u64,
    mr_iid: u64,
) -> Result<Listing<GitLabMrChange>, String> {
    let base = normalize_server_url(server_url)?;
    let url = format!("{base}/api/v4/projects/{project_id}/merge_requests/{mr_iid}/changes");
    parse_mr_changes_json(&gitlab_get_json(&url, token)?)
}

/// Parse `/api/v4/projects/:id/pipelines` JSON response.
pub fn parse_pipelines_json(body: &str) -> Result<Vec<GitLabPipeline>, String> {
    serde_json::from_str::<Vec<GitLabPipeline>>(body)
        .map_err(|e| format!("Unexpected GitLab pipelines response: {e}"))
}

/// Parse `/api/v4/projects/:id/pipelines/:pipeline_id/jobs` JSON response.
pub fn parse_jobs_json(body: &str) -> Result<Vec<GitLabJob>, String> {
    serde_json::from_str::<Vec<GitLabJob>>(body)
        .map_err(|e| format!("Unexpected GitLab jobs response: {e}"))
}

/// Load one page of recent history, or all changes since the cached update time.
pub fn fetch_pipelines(
    server_url: &str,
    token: &str,
    project_id: u64,
    updated_after: Option<&str>,
) -> Result<Listing<GitLabPipeline>, String> {
    let base = normalize_server_url(server_url)?;
    let mut url = format!(
        "{base}/api/v4/projects/{project_id}/pipelines?order_by=updated_at&sort=desc"
    );
    if let Some(updated_after) = updated_after {
        url.push_str("&updated_after=");
        url.push_str(&percent_encode_project_path(updated_after));
    }

    get_pages(&url, token, if updated_after.is_some() { MAX_PAGES } else { 1 }, parse_pipelines_json).first(|items| items)
}

/// Fetch one pipeline via read-only `GET /api/v4/projects/:id/pipelines/:pipeline_id`.
pub fn fetch_pipeline(server_url: &str, token: &str, project_id: u64, pipeline_id: u64) -> Result<GitLabPipeline, String> {
    let base = normalize_server_url(server_url)?;
    let body = gitlab_get_json(&format!("{base}/api/v4/projects/{project_id}/pipelines/{pipeline_id}"), token)?;
    serde_json::from_str(&body).map_err(|error| format!("Unexpected GitLab pipeline response: {error}"))
}

/// Fetch jobs for a pipeline via read-only `GET /api/v4/projects/:id/pipelines/:pipeline_id/jobs`.
pub fn fetch_pipeline_jobs(
    server_url: &str,
    token: &str,
    project_id: u64,
    pipeline_id: u64,
) -> Result<Vec<GitLabJob>, String> {
    let base = normalize_server_url(server_url)?;
    let url = format!("{base}/api/v4/projects/{project_id}/pipelines/{pipeline_id}/jobs");
    get_pages(&url, token, MAX_PAGES, parse_jobs_json).all()
}

/// Fetch plain-text job output log via read-only `GET /api/v4/projects/:id/jobs/:job_id/trace`.
pub fn fetch_job_trace(
    server_url: &str,
    token: &str,
    project_id: u64,
    job_id: u64,
) -> Result<String, String> {
    let base = normalize_server_url(server_url)?;
    let url = format!("{base}/api/v4/projects/{project_id}/jobs/{job_id}/trace");
    let raw = gitlab_get_raw(&url, token, "text/plain")?;
    Ok(strip_ansi_codes(&raw))
}

/// Parse `/api/v4/projects/:id/issues` JSON response.
pub fn parse_issues_json(body: &str) -> Result<Vec<GitLabIssue>, String> {
    serde_json::from_str::<Vec<GitLabIssue>>(body)
        .map_err(|e| format!("Unexpected GitLab issues response: {e}"))
}

/// Parse `/api/v4/projects/:id/issues/:iid` JSON response.
pub fn parse_issue_json(body: &str) -> Result<GitLabIssue, String> {
    serde_json::from_str::<GitLabIssue>(body)
        .map_err(|e| format!("Unexpected GitLab issue response: {e}"))
}

/// Fetch project issues via read-only `GET /api/v4/projects/:id/issues`.
pub fn fetch_issues(
    server_url: &str,
    token: &str,
    project_id: u64,
    state: &str,
) -> Result<Listing<GitLabIssue>, String> {
    let base = normalize_server_url(server_url)?;
    let safe_state = match state {
        "closed" => "closed",
        "all" => "all",
        _ => "opened",
    };
    let url = format!(
        "{base}/api/v4/projects/{project_id}/issues?state={safe_state}&order_by=updated_at&sort=desc"
    );
    get_pages(&url, token, LIST_PAGES, parse_issues_json).first(|items| merge_unique_issues(vec![items]))
}

/// Fetch full read-only Issue details and comments via HTTP GET only.
pub fn fetch_issue_detail(
    server_url: &str,
    token: &str,
    project_id: u64,
    issue_iid: u64,
) -> Result<GitLabIssueDetail, String> {
    let base = normalize_server_url(server_url)?;
    let issue_url = format!("{base}/api/v4/projects/{project_id}/issues/{issue_iid}");
    let notes_url = format!(
        "{base}/api/v4/projects/{project_id}/issues/{issue_iid}/notes?sort=asc&activity_filter=only_comments"
    );
    let issue = parse_issue_json(&gitlab_get_json(&issue_url, token)?)?;
    let notes = get_pages(&notes_url, token, MAX_PAGES, parse_mr_notes_json);
    Ok(GitLabIssueDetail { issue, notes_complete: notes.is_complete(), notes: notes.items })
}

/// Fetch project metadata by numeric ID via read-only `GET /api/v4/projects/:id`.
pub fn fetch_project_by_id(
    server_url: &str,
    token: &str,
    project_id: u64,
) -> Result<GitLabProject, String> {
    let base = normalize_server_url(server_url)?;
    let url = format!("{base}/api/v4/projects/{project_id}");
    let body = gitlab_get_json(&url, token)?;
    parse_project_json(&body)
}

/// Parse `/api/v4/projects/:id/merge_requests/:iid/discussions` JSON response.
pub fn parse_discussions_json(body: &str) -> Result<Vec<GitLabDiscussion>, String> {
    serde_json::from_str::<Vec<GitLabDiscussion>>(body)
        .map_err(|e| format!("Unexpected GitLab discussions response: {e}"))
}

/// Fetch threaded discussions (including inline diff locations) for a Merge Request.
pub fn fetch_merge_request_discussions(
    server_url: &str,
    token: &str,
    project_id: u64,
    mr_iid: u64,
) -> Result<Vec<GitLabDiscussion>, String> {
    let base = normalize_server_url(server_url)?;
    get_discussions(&base, token, project_id, mr_iid).all().map(with_comments)
}

/// Sample MR discussions for the `--screenshot-launchpad` preview (never contacts a server).
pub fn sample_mr_discussions(mr_iid: u64) -> Vec<GitLabDiscussion> {
    if mr_iid != 142 {
        return Vec::new();
    }
    vec![
        GitLabDiscussion {
            id: "d1".into(),
            individual_note: false,
            notes: vec![
                GitLabDiscussionNote {
                    id: 1,
                    body: "Should we guard against empty hunks when the file only has mode changes?"
                        .into(),
                    author: GitLabAuthor {
                        username: "alex".into(),
                        name: "Alex Rivera".into(),
                    },
                    created_at: "2026-12-01T08:50:00Z".into(),
                    system: false,
                    resolvable: true,
                    resolved: Some(false),
                    position: Some(GitLabDiscussionPosition {
                        old_path: Some("src/workspace/diff.rs".into()),
                        new_path: Some("src/workspace/diff.rs".into()),
                        old_line: None,
                        new_line: Some(148),
                    }),
                },
                GitLabDiscussionNote {
                    id: 2,
                    body: "Good catch — added an early return when the hunk list is empty.".into(),
                    author: GitLabAuthor {
                        username: "sam".into(),
                        name: "Sam Patel".into(),
                    },
                    created_at: "2026-12-01T09:12:00Z".into(),
                    system: false,
                    resolvable: true,
                    resolved: Some(false),
                    position: None,
                },
            ],
        },
        GitLabDiscussion {
            id: "d2".into(),
            individual_note: true,
            notes: vec![GitLabDiscussionNote {
                id: 3,
                body: "Benchmarked on a 12k-line diff: staging time dropped from 180ms to 14ms."
                    .into(),
                author: GitLabAuthor {
                    username: "sam".into(),
                    name: "Sam Patel".into(),
                },
                created_at: "2026-12-01T08:30:00Z".into(),
                system: false,
                resolvable: true,
                resolved: Some(true),
                position: None,
            }],
        },
    ]
}

/// Aggregated open GitLab Merge Requests and Issues for Launchpad.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitLabLaunchpadData {
    /// Who you are on each service.
    pub usernames: Vec<(GitHost, String)>,
    pub merge_requests: Vec<GitLabMergeRequest>,
    pub issues: Vec<GitLabIssue>,
    /// Why some of it is missing.
    pub problem: Option<String>,
}

impl GitLabLaunchpadData {
    pub fn username(&self, host: GitHost) -> Option<&str> {
        self.usernames.iter().find(|(h, _)| *h == host).map(|(_, name)| name.as_str())
    }

    /// Adds another service's items, keeping the newest first.
    pub fn add(&mut self, other: Self) {
        self.usernames.extend(other.usernames);
        self.merge_requests = merge_unique_mrs(vec![std::mem::take(&mut self.merge_requests), other.merge_requests]);
        self.issues = merge_unique_issues(vec![std::mem::take(&mut self.issues), other.issues]);
    }
}

pub(crate) fn merge_unique_mrs(batches: Vec<Vec<GitLabMergeRequest>>) -> Vec<GitLabMergeRequest> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for batch in batches {
        for mr in batch {
            let key = (mr.project_id, mr.iid, mr.web_url.clone());
            if seen.insert(key) {
                out.push(mr);
            }
        }
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    out
}

pub(crate) fn merge_unique_issues(batches: Vec<Vec<GitLabIssue>>) -> Vec<GitLabIssue> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for batch in batches {
        for issue in batch {
            let key = (issue.project_id, issue.iid, issue.web_url.clone());
            if seen.insert(key) {
                out.push(issue);
            }
        }
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    out
}

/// Fetch all open Merge Requests and Issues involving the authenticated GitLab user
/// across accessible projects (strictly read-only HTTP `GET` requests).
pub fn fetch_launchpad(server_url: &str, token: &str) -> Result<GitLabLaunchpadData, String> {
    let base = normalize_server_url(server_url)?;
    // A remembered name may belong to a previous token, so always ask.
    let username = fetch_current_user(&base, token)?.username;

    let mut problems: Vec<String> = Vec::new();
    let mut failed = 0;
    let list = |path: &str| format!("{base}/api/v4/{path}&order_by=updated_at&sort=desc");
    let mut note = |error: Option<String>, more: bool, nothing: bool| {
        failed += usize::from(error.is_some() && nothing);
        let problem = error.or_else(|| more.then(|| format!("Only the newest {LIST_LIMIT} items of a long list are shown.")));
        problems.extend(problem);
    };

    let mut scopes = vec!["scope=created_by_me".to_string(), "scope=assigned_to_me".into()];
    if !username.is_empty() {
        scopes.push(format!("scope=all&reviewer_username={}", percent_encode_project_path(&username)));
    }
    let mut mr_batches = Vec::new();
    for scope in &scopes {
        let found = get_pages(&list(&format!("merge_requests?state=opened&{scope}")), token, LIST_PAGES, parse_merge_requests_json);
        note(found.error, found.more, found.items.is_empty());
        mr_batches.push(found.items);
    }
    let mut issue_batches = Vec::new();
    for scope in ["assigned_to_me", "created_by_me"] {
        let found = get_pages(&list(&format!("issues?state=opened&scope={scope}")), token, LIST_PAGES, parse_issues_json);
        note(found.error, found.more, found.items.is_empty());
        issue_batches.push(found.items);
    }

    let nothing = failed == scopes.len() + issue_batches.len();
    let mut seen = std::collections::HashSet::new();
    problems.retain(|problem| seen.insert(problem.clone()));
    let problem = problems.join(" ");
    if nothing {
        return Err(problem);
    }
    Ok(GitLabLaunchpadData {
        usernames: vec![(GitHost::GitLab, username)],
        merge_requests: merge_unique_mrs(mr_batches),
        issues: merge_unique_issues(issue_batches),
        problem: (!problem.is_empty()).then(|| format!("Some GitLab items may be missing. {problem}")),
    })
}

/// Sample accessible GitLab projects for the `--screenshot-clone-dialog` preview (never contacts a server).
pub fn sample_browse_projects() -> Vec<GitLabProject> {
    vec![
        GitLabProject {
            host: GitHost::GitLab,
            id: 101,
            name: "desktop-client".into(),
            path_with_namespace: "core/desktop-client".into(),
            web_url: "https://gitlab.example.com/core/desktop-client".into(),
            ssh_url_to_repo: "git@gitlab.example.com:core/desktop-client.git".into(),
            http_url_to_repo: "https://gitlab.example.com/core/desktop-client.git".into(),
            default_branch: Some("main".into()),
            visibility: "private".into(),
            description: Some("Cross-platform desktop Git client".into()),
            open_issues_count: Some(12),
            last_activity_at: "2026-12-18T14:22:00Z".into(),
        },
        GitLabProject {
            host: GitHost::GitLab,
            id: 102,
            name: "ui-kit".into(),
            path_with_namespace: "core/ui-kit".into(),
            web_url: "https://gitlab.example.com/core/ui-kit".into(),
            ssh_url_to_repo: "git@gitlab.example.com:core/ui-kit.git".into(),
            http_url_to_repo: "https://gitlab.example.com/core/ui-kit.git".into(),
            default_branch: Some("main".into()),
            visibility: "internal".into(),
            description: Some("Shared UI components and icons".into()),
            open_issues_count: Some(4),
            last_activity_at: "2026-12-16T09:10:00Z".into(),
        },
        GitLabProject {
            host: GitHost::GitLab,
            id: 103,
            name: "sync-service".into(),
            path_with_namespace: "platform/sync-service".into(),
            web_url: "https://gitlab.example.com/platform/sync-service".into(),
            ssh_url_to_repo: "git@gitlab.example.com:platform/sync-service.git".into(),
            http_url_to_repo: "https://gitlab.example.com/platform/sync-service.git".into(),
            default_branch: Some("develop".into()),
            visibility: "private".into(),
            description: Some("Background repository sync daemon".into()),
            open_issues_count: Some(2),
            last_activity_at: "2026-12-12T18:45:00Z".into(),
        },
    ]
}

/// Sample Launchpad items for the `--screenshot-launchpad` preview (never contacts a server).
pub fn sample_launchpad_data() -> GitLabLaunchpadData {
    let me = GitLabAuthor {
        username: "alex".into(),
        name: "Alex Rivera".into(),
    };
    let teammate = GitLabAuthor {
        username: "sam".into(),
        name: "Sam Patel".into(),
    };
    GitLabLaunchpadData {
        problem: None,
        usernames: vec![(GitHost::GitLab, "alex".into())],
        merge_requests: vec![
            GitLabMergeRequest {
                host: GitHost::GitLab,
                from_fork: false,
                iid: 142,
                project_id: 101,
                title: "Streamline diff hunk staging for large files".into(),
                description: Some("Avoids re-parsing unchanged hunks.".into()),
                state: "opened".into(),
                draft: false,
                work_in_progress: false,
                web_url: "https://gitlab.example.com/core/desktop-client/-/merge_requests/142".into(),
                source_branch: "perf/diff-hunks".into(),
                target_branch: "main".into(),
                author: teammate.clone(),
                assignees: vec![teammate.clone()],
                reviewers: vec![me.clone()],
                labels: vec!["performance".into(), "review".into()],
                detailed_merge_status: Some("not_approved".into()),
                merge_status: Some("can_be_merged".into()),
                user_notes_count: 4,
                updated_at: "2026-12-01T09:15:00Z".into(),
                sha: None,
                references: Some(GitLabReferences {
                    short: "!142".into(),
                    relative: "!142".into(),
                    full: "core/desktop-client!142".into(),
                }),
                head_pipeline: Some(GitLabHeadPipeline { status: "success".into() }),
            },
            GitLabMergeRequest {
                host: GitHost::GitLab,
                from_fork: false,
                iid: 89,
                project_id: 102,
                title: "Add keyboard navigation for Git Console filters".into(),
                description: None,
                state: "opened".into(),
                draft: false,
                work_in_progress: false,
                web_url: "https://gitlab.example.com/core/ui-kit/-/merge_requests/89".into(),
                source_branch: "feat/console-keys".into(),
                target_branch: "main".into(),
                author: me.clone(),
                assignees: vec![me.clone()],
                reviewers: vec![teammate.clone()],
                labels: vec!["ux".into()],
                detailed_merge_status: Some("mergeable".into()),
                merge_status: Some("can_be_merged".into()),
                user_notes_count: 2,
                updated_at: "2026-12-01T08:40:00Z".into(),
                sha: None,
                references: Some(GitLabReferences {
                    short: "!89".into(),
                    relative: "!89".into(),
                    full: "core/ui-kit!89".into(),
                }),
                head_pipeline: Some(GitLabHeadPipeline { status: "success".into() }),
            },
            GitLabMergeRequest {
                host: GitHost::GitLab,
                from_fork: false,
                iid: 138,
                project_id: 101,
                title: "Draft: Migrate workspace layout persistence".into(),
                description: None,
                state: "opened".into(),
                draft: true,
                work_in_progress: false,
                web_url: "https://gitlab.example.com/core/desktop-client/-/merge_requests/138".into(),
                source_branch: "wip/layout-v2".into(),
                target_branch: "main".into(),
                author: me.clone(),
                assignees: vec![me.clone()],
                reviewers: vec![],
                labels: vec!["refactor".into()],
                detailed_merge_status: Some("draft_status".into()),
                merge_status: Some("can_be_merged".into()),
                user_notes_count: 1,
                updated_at: "2026-11-30T17:20:00Z".into(),
                sha: None,
                references: Some(GitLabReferences {
                    short: "!138".into(),
                    relative: "!138".into(),
                    full: "core/desktop-client!138".into(),
                }),
                head_pipeline: None,
            },
        ],
        issues: vec![
            GitLabIssue {
                host: GitHost::GitLab,
                iid: 311,
                project_id: 101,
                title: "Remember collapsed sidebar sections per repository".into(),
                description: None,
                state: "opened".into(),
                web_url: "https://gitlab.example.com/core/desktop-client/-/issues/311".into(),
                author: teammate.clone(),
                assignees: vec![me.clone()],
                labels: vec!["enhancement".into(), "sidebar".into()],
                milestone: Some(GitLabMilestone {
                    title: "v1.4".into(),
                    state: "active".into(),
                }),
                user_notes_count: 3,
                updated_at: "2026-12-01T09:05:00Z".into(),
                references: Some(GitLabReferences {
                    short: "#311".into(),
                    relative: "#311".into(),
                    full: "core/desktop-client#311".into(),
                }),
            },
            GitLabIssue {
                host: GitHost::GitLab,
                iid: 74,
                project_id: 102,
                title: "High-DPI icon crispness on external monitors".into(),
                description: None,
                state: "opened".into(),
                web_url: "https://gitlab.example.com/core/ui-kit/-/issues/74".into(),
                author: me,
                assignees: vec![],
                labels: vec!["bug".into()],
                milestone: None,
                user_notes_count: 1,
                updated_at: "2026-11-29T14:10:00Z".into(),
                references: Some(GitLabReferences {
                    short: "#74".into(),
                    relative: "#74".into(),
                    full: "core/ui-kit#74".into(),
                }),
            },
        ],
    }
}

/// Parse `/api/v4/projects` JSON list response.
pub fn parse_projects_list_json(body: &str) -> Result<Vec<GitLabProject>, String> {
    serde_json::from_str::<Vec<GitLabProject>>(body)
        .map_err(|e| format!("Unexpected GitLab projects list response: {e}"))
}

/// Browse accessible GitLab projects via read-only `GET /api/v4/projects`.
pub fn fetch_accessible_projects(
    server_url: &str,
    token: &str,
    search: &str,
) -> Result<Listing<GitLabProject>, String> {
    let base = normalize_server_url(server_url)?;
    let mut url = format!("{base}/api/v4/projects?membership=true&order_by=last_activity_at&sort=desc");
    if !search.trim().is_empty() {
        url.push_str(&format!("&search={}", percent_encode_project_path(search.trim())));
    }
    get_pages(&url, token, LIST_PAGES, parse_projects_list_json).first(|mut projects| {
        let mut seen = std::collections::HashSet::new();
        projects.retain(|project| seen.insert(project.id));
        projects
    })
}

/// Format a Merge Request's metadata, description, and file diffs into `(context, unified_diff)`
/// for a strictly local AI code review.
pub fn format_mr_review_input(
    mr: &GitLabMergeRequest,
    changes: &[GitLabMrChange],
) -> (String, String) {
    let mut context = format!(
        "{} {} {}: {}\nAuthor: {}\nBranches: {} → {}\nStatus: {}",
        mr.host.name(),
        mr.host.request_title(),
        mr.number(),
        mr.title,
        mr.author.display_name(),
        mr.source_branch,
        mr.target_branch,
        mr.status_label(),
    );
    if !mr.labels.is_empty() {
        context.push_str(&format!("\nLabels: {}", mr.labels.join(", ")));
    }
    if let Some(desc) = mr.description.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        context.push_str(&format!("\n\nDescription:\n{desc}"));
    }

    let mut patch = String::new();
    for ch in changes {
        let old_p = if ch.old_path.is_empty() {
            ch.new_path.as_str()
        } else {
            ch.old_path.as_str()
        };
        let new_p = if ch.new_path.is_empty() {
            ch.old_path.as_str()
        } else {
            ch.new_path.as_str()
        };
        patch.push_str(&format!("diff --git a/{old_p} b/{new_p}\n"));
        if ch.new_file {
            patch.push_str("--- /dev/null\n");
            patch.push_str(&format!("+++ b/{new_p}\n"));
        } else if ch.deleted_file {
            patch.push_str(&format!("--- a/{old_p}\n"));
            patch.push_str("+++ /dev/null\n");
        } else {
            patch.push_str(&format!("--- a/{old_p}\n"));
            patch.push_str(&format!("+++ b/{new_p}\n"));
        }
        patch.push_str(&ch.diff);
        if !ch.diff.ends_with('\n') {
            patch.push('\n');
        }
    }

    (context, patch)
}

pub fn format_mr_explanation_input(
    project: &GitLabProject,
    detail: &GitLabMrDetail,
    changes: &[GitLabMrChange],
    commits: Option<&Listing<String>>,
) -> (String, String) {
    use std::fmt::Write as _;

    let (mut context, patch) = format_mr_review_input(&detail.mr, changes);
    let _ = write!(
        context,
        "\n\nProject: {}\nProject description: {}\nState: {}",
        project.path_with_namespace,
        project.description.as_deref().unwrap_or("Unavailable"),
        detail.mr.state,
    );
    let _ = write!(context, "\n\nChanged files (as returned by {}):", project.host.name());
    if changes.is_empty() {
        context.push_str(" None returned.");
    }
    for change in changes {
        let action = if change.renamed_file {
            "renamed"
        } else if change.new_file {
            "added"
        } else if change.deleted_file {
            "deleted"
        } else {
            "modified"
        };
        let _ = write!(context, "\n- {action}: {}", change.new_path);
        if change.renamed_file || change.deleted_file {
            let _ = write!(context, " (previous path: {})", change.old_path);
        }
        if change.diff.trim().is_empty() {
            context.push_str(" (no patch supplied)");
        }
    }
    context.push_str("\n\nCommit messages:");
    match commits {
        Some(messages) if messages.is_empty() => context.push_str(" None returned."),
        Some(messages) => {
            if messages.cut {
                let _ = write!(context, " Only the first {} are listed. There are more.", messages.len());
            }
            for message in messages.iter() {
                let _ = write!(context, "\n\n- {}", message.trim());
            }
        }
        None => context.push_str(" Unavailable."),
    }
    context.push_str("\n\nDiscussion:");
    if !detail.notes_complete {
        context.push_str(" Some or all comments could not be retrieved.");
    }
    let mut wrote_comment = false;
    let mut comment = |reply: bool, author: &GitLabAuthor, place: Option<String>, resolvable: bool, resolved: Option<bool>, body: &str| {
        let status = match resolved {
            Some(true) => " (resolved)",
            Some(false) if resolvable => " (unresolved)",
            _ => "",
        };
        let place = place.map(|place| format!(" on {place}")).unwrap_or_default();
        let start = if reply { "\n  - Reply from" } else { "\n\n-" };
        wrote_comment = true;
        let _ = write!(context, "{start} {}{place}{status}: {}", author.display_name(), body.trim());
    };
    // The same threads that the viewer shows. An old server only has a plain list.
    for discussion in &detail.discussions {
        for (index, note) in discussion.user_notes().into_iter().enumerate() {
            let place = discussion.location_label().filter(|_| index == 0);
            comment(index > 0, &note.author, place, note.resolvable, note.resolved, &note.body);
        }
    }
    if detail.discussions.is_empty() {
        for note in detail.notes.iter().filter(|note| !note.system) {
            comment(false, &note.author, None, note.resolvable, note.resolved, &note.body);
        }
    }
    if !wrote_comment {
        context.push_str(" No comments available.");
    }
    (context, patch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_server_urls() {
        assert_eq!(normalize_server_url("").unwrap(), "https://gitlab.com");
        assert_eq!(
            normalize_server_url("gitlab.example.com/").unwrap(),
            "https://gitlab.example.com"
        );
        assert_eq!(
            normalize_server_url("https://gitlab.corp.internal:8443/").unwrap(),
            "https://gitlab.corp.internal:8443"
        );
        assert_eq!(
            normalize_server_url("http://localhost:8080/").unwrap(),
            "http://localhost:8080"
        );
        assert_eq!(
            normalize_server_url("http://192.0.2.10:8080/").unwrap(),
            "http://192.0.2.10:8080"
        );
        assert_eq!(
            normalize_server_url("http://gitlab.example.com/").unwrap(),
            "http://gitlab.example.com"
        );
    }

    #[test]
    fn matches_ssh_remote_against_http_gitlab_server_and_ssh_config_alias() {
        let remotes = vec![
            (
                "origin".into(),
                "git@192.0.2.10:example/my-app.git".into(),
            ),
            (
                "alt".into(),
                "ssh://git@gitlab.lan:2222/team/sub/repo.git".into(),
            ),
        ];
        let matched = detect_matching_remote(GitHost::GitLab, &remotes, "http://192.0.2.10:8080").unwrap();
        assert_eq!(matched.remote_name, "origin");
        assert_eq!(matched.project_path, "example/my-app");

        let matched_alt = detect_matching_remote(GitHost::GitLab, &remotes, "http://gitlab.lan").unwrap();
        assert_eq!(matched_alt.remote_name, "alt");
        assert_eq!(matched_alt.project_path, "team/sub/repo");

        let ssh_cfg = "Host gitlab-lan\n  HostName 192.0.2.10\n  User git\n";
        assert_eq!(
            resolve_ssh_hostname_from_config("gitlab-lan", ssh_cfg).as_deref(),
            Some("192.0.2.10")
        );

        let remote_v_lines = vec![
            "origin\tgit@gitlab.example.com:team/sub/app.git (fetch)".to_string(),
            "origin\tgit@gitlab.example.com:team/sub/app.git (push)".to_string(),
            "backup\thttps://github.com/team/app.git (fetch)".to_string(),
        ];
        let parsed = parse_git_remote_v_lines(&remote_v_lines);
        assert_eq!(parsed.len(), 2);
        let matched_v = detect_matching_remote(GitHost::GitLab, &parsed, "https://gitlab.example.com").unwrap();
        assert_eq!(matched_v.remote_name, "origin");
        assert_eq!(matched_v.project_path, "team/sub/app");

        let sub_path_remotes = vec![(
            "origin".into(),
            "https://corp.example.com/gitlab/team/app.git".into(),
        )];
        let matched_sub =
            detect_matching_remote(GitHost::GitLab, &sub_path_remotes, "https://corp.example.com/gitlab").unwrap();
        assert_eq!(matched_sub.project_path, "team/app");
    }

    #[test]
    fn parses_ssh_https_and_subgroup_remotes() {
        assert_eq!(
            parse_remote_host_and_path("git@gitlab.com:team/app.git"),
            Some(("gitlab.com".into(), "team/app".into()))
        );
        assert_eq!(
            parse_remote_host_and_path("git@gitlab.example.com:org/sub/deep/repo.git"),
            Some(("gitlab.example.com".into(), "org/sub/deep/repo".into()))
        );
        assert_eq!(
            parse_remote_host_and_path("ssh://git@gitlab.example.com:2222/org/repo.git"),
            Some(("gitlab.example.com".into(), "org/repo".into()))
        );
        assert_eq!(
            parse_remote_host_and_path("https://oauth2@gitlab.com/org/sub/repo.git/"),
            Some(("gitlab.com".into(), "org/sub/repo".into()))
        );
        assert_eq!(parse_remote_host_and_path("/local/path/repo.git"), None);
    }

    #[test]
    fn detects_matching_remote_preferring_origin() {
        let remotes = vec![
            (
                "upstream".into(),
                "https://gitlab.com/other/project.git".into(),
            ),
            (
                "origin".into(),
                "git@gitlab.com:my-team/sub/project.git".into(),
            ),
            ("github".into(), "git@github.com:user/project.git".into()),
        ];
        let matched = detect_matching_remote(GitHost::GitLab, &remotes, "https://gitlab.com").unwrap();
        assert_eq!(matched.remote_name, "origin");
        assert_eq!(matched.project_path, "my-team/sub/project");

        assert!(detect_matching_remote(GitHost::GitLab, &remotes, "https://gitlab.selfhosted.io").is_none());
    }

    #[test]
    fn percent_encodes_nested_project_paths() {
        assert_eq!(
            percent_encode_project_path("group/sub group/my-repo"),
            "group%2Fsub%20group%2Fmy-repo"
        );
    }

    #[test]
    fn parses_gitlab_user_and_project_json() {
        let user = parse_user_json(
            r#"{"id":42,"username":"codaflux","name":"Codaflux Dev","web_url":"https://gitlab.com/codaflux"}"#,
        )
        .unwrap();
        assert_eq!(user.id, 42);
        assert_eq!(user.username, "codaflux");
        assert_eq!(user.name, "Codaflux Dev");

        let proj = parse_project_json(
            r#"{"id":99,"name":"sample-app","path_with_namespace":"team/sample-app","web_url":"https://gitlab.com/team/sample-app","default_branch":"main","visibility":"private","open_issues_count":5}"#,
        )
        .unwrap();
        assert_eq!(proj.id, 99);
        assert_eq!(proj.path_with_namespace, "team/sample-app");
        assert_eq!(proj.default_branch.as_deref(), Some("main"));
        assert_eq!(proj.open_issues_count, Some(5));
    }

    #[test]
    fn project_cache_hits_within_ttl() {
        let mut cache = GitLabProjectCache::default();
        let proj = GitLabProject {
            host: GitHost::GitLab,
            id: 1,
            name: "demo".into(),
            path_with_namespace: "org/demo".into(),
            web_url: "https://gitlab.com/org/demo".into(),
            ssh_url_to_repo: "git@gitlab.com:org/demo.git".into(),
            http_url_to_repo: "https://gitlab.com/org/demo.git".into(),
            default_branch: Some("main".into()),
            visibility: "private".into(),
            description: None,
            open_issues_count: Some(0),
            last_activity_at: "2026-11-24T12:00:00Z".into(),
        };
        cache.insert("https://gitlab.com", "org/demo", proj.clone());
        assert_eq!(
            cache.get("https://GITLAB.COM", "ORG/DEMO", Duration::from_secs(60)),
            Some(proj)
        );
        assert_eq!(
            cache.get("https://gitlab.com", "org/demo", Duration::ZERO),
            None
        );
    }

    #[test]
    fn parses_merge_requests_notes_and_changes() {
        let mrs = parse_merge_requests_json(
            r#"[
                {
                    "iid": 17,
                    "title": "Draft: Add read-only MR viewer",
                    "description": "Shows **Markdown** and diffs.",
                    "state": "opened",
                    "draft": true,
                    "work_in_progress": true,
                    "web_url": "https://gitlab.com/team/app/-/merge_requests/17",
                    "source_branch": "feat/mr-viewer",
                    "target_branch": "main",
                    "author": {"username": "codaflux", "name": "Codaflux Dev"},
                    "assignees": [{"username": "codaflux", "name": "Codaflux Dev"}],
                    "labels": ["ui", "gitlab"],
                    "detailed_merge_status": "draft_status",
                    "user_notes_count": 2,
                    "updated_at": "2026-11-24T12:00:00Z"
                }
            ]"#,
        )
        .unwrap();
        assert_eq!(mrs.len(), 1);
        assert_eq!(mrs[0].iid, 17);
        assert!(mrs[0].is_draft());
        assert!(mrs[0].is_assigned_to("codaflux"));
        assert_eq!(mrs[0].status_label(), "Draft");

        let notes = parse_mr_notes_json(
            r#"[
                {
                    "id": 101,
                    "body": "Looks great!",
                    "author": {"username": "alice", "name": "Alice"},
                    "created_at": "2026-11-24T12:05:00Z",
                    "system": false,
                    "resolvable": true,
                    "resolved": false
                }
            ]"#,
        )
        .unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].author.display_name(), "Alice (@alice)");
        assert!(!notes[0].system);

        let changes = parse_mr_changes_json(
            r#"{
                "changes": [
                    {
                        "old_path": "src/lib.rs",
                        "new_path": "src/lib.rs",
                        "new_file": false,
                        "renamed_file": false,
                        "deleted_file": false,
                        "diff": "@@ -1,2 +1,3 @@\n fn a() {}\n+fn b() {}\n"
                    }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].new_path, "src/lib.rs");
        assert!(changes[0].diff.contains("+fn b() {}"));
    }

    #[test]
    fn parses_pipelines_jobs_durations_and_strips_ansi() {
        let pipelines = parse_pipelines_json(
            r#"[
                {
                    "id": 501,
                    "iid": 12,
                    "sha": "abcdef1234567890",
                    "ref": "main",
                    "status": "success",
                    "web_url": "https://gitlab.com/team/app/-/pipelines/501",
                    "created_at": "2026-11-24T10:00:00Z",
                    "updated_at": "2026-11-24T10:02:00Z"
                }
            ]"#,
        )
        .unwrap();
        assert_eq!(pipelines.len(), 1);
        assert_eq!(pipelines[0].id, 501);
        assert_eq!(pipelines[0].ref_name, "main");
        assert_eq!(pipelines[0].status_display().1, "Passed");

        let jobs = parse_jobs_json(
            r#"[
                {
                    "id": 9001,
                    "name": "cargo test",
                    "stage": "test",
                    "status": "failed",
                    "duration": 72.4,
                    "web_url": "https://gitlab.com/team/app/-/jobs/9001",
                    "allow_failure": false
                }
            ]"#,
        )
        .unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].stage, "test");
        assert_eq!(jobs[0].formatted_duration(), "1m 12s");
        assert_eq!(format_duration_secs(Some(42.0)), "42s");
        assert_eq!(format_duration_secs(None), "—");

        let clean = strip_ansi_codes("\x1b[32mPASS\x1b[0m line 1\r\n\x1b[31;1mFAIL\x1b[0m line 2");
        assert_eq!(clean, "PASS line 1\nFAIL line 2");
    }

    #[test]
    fn parses_issues_with_milestones_labels_and_assignees() {
        let issues = parse_issues_json(
            r#"[
                {
                    "iid": 42,
                    "title": "Add read-only issue viewer",
                    "description": "Display **Markdown** and comments.",
                    "state": "opened",
                    "web_url": "https://gitlab.com/team/app/-/issues/42",
                    "author": {"username": "codaflux", "name": "Codaflux Dev"},
                    "assignees": [{"username": "codaflux", "name": "Codaflux Dev"}],
                    "labels": ["enhancement", "gitlab"],
                    "milestone": {"title": "v1.0", "state": "active"},
                    "user_notes_count": 3,
                    "updated_at": "2026-11-24T12:30:00Z"
                }
            ]"#,
        )
        .unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].iid, 42);
        assert!(issues[0].is_open());
        assert!(issues[0].is_assigned_to("codaflux"));
        assert_eq!(
            issues[0].milestone.as_ref().map(|m| m.title.as_str()),
            Some("v1.0")
        );
    }

    #[test]
    fn parses_accessible_projects_list_and_clone_urls() {
        let projects = parse_projects_list_json(
            r#"[
                {
                    "id": 7,
                    "name": "platform",
                    "path_with_namespace": "acme/core/platform",
                    "web_url": "https://gitlab.com/acme/core/platform",
                    "ssh_url_to_repo": "git@gitlab.com:acme/core/platform.git",
                    "http_url_to_repo": "https://gitlab.com/acme/core/platform.git",
                    "default_branch": "main",
                    "visibility": "internal",
                    "description": "Core platform services",
                    "last_activity_at": "2026-11-24T09:15:00Z"
                }
            ]"#,
        )
        .unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(
            projects[0].preferred_clone_url(),
            "git@gitlab.com:acme/core/platform.git"
        );
        assert_eq!(projects[0].last_activity_date(), "2026-11-24");
    }

    #[test]
    fn formats_mr_review_input_with_metadata_and_unified_diff() {
        let mr = GitLabMergeRequest {
            host: GitHost::GitLab,
            from_fork: false,
            iid: 23,
            project_id: 7,
            title: "Fix race condition".into(),
            description: Some("Prevents duplicate requests.".into()),
            state: "opened".into(),
            draft: false,
            work_in_progress: false,
            web_url: "https://gitlab.com/team/app/-/merge_requests/23".into(),
            source_branch: "fix/race".into(),
            target_branch: "main".into(),
            author: GitLabAuthor {
                username: "codaflux".into(),
                name: "Codaflux Dev".into(),
            },
            assignees: vec![],
            reviewers: vec![],
            labels: vec!["bug".into()],
            detailed_merge_status: Some("mergeable".into()),
            merge_status: None,
            user_notes_count: 0,
            updated_at: String::new(),
            sha: None,
            references: None,
            head_pipeline: None,
        };
        let changes = vec![GitLabMrChange {
            old_path: "src/app.rs".into(),
            new_path: "src/app.rs".into(),
            new_file: false,
            renamed_file: false,
            deleted_file: false,
            too_large: false,
            collapsed: false,
            diff: "@@ -1,2 +1,3 @@\n fn run() {}\n+fn guard() {}\n".into(),
        }];
        let (ctx, patch) = format_mr_review_input(&mr, &changes);
        assert!(ctx.contains("GitLab Merge Request !23: Fix race condition"));
        assert!(ctx.contains("fix/race → main"));
        assert!(ctx.contains("Prevents duplicate requests."));
        assert!(patch.contains("diff --git a/src/app.rs b/src/app.rs"));
        assert_eq!(missing_patches(GitHost::GitLab, &Listing::new(changes, false)), None);
        let large = parse_mr_changes_json(r#"{"changes":[{"new_path":"big.json","diff":"","too_large":true},{"new_path":"logo.png","diff":""},{"new_path":"more.json","diff":"","collapsed":true}]}"#).unwrap();
        assert!(missing_patches(GitHost::GitLab, &large).unwrap().starts_with("GitLab did not send the changes of big.json and more.json, because"));
        assert!(patch.contains("+fn guard() {}"));
        // GitLab marks an answer that does not have all files.
        let part = parse_mr_changes_json(r#"{"changes":[{"new_path":"a.rs","diff":"@@ -1 +1 @@\n-a\n+b"}],"overflow":true}"#).unwrap();
        let warning = missing_patches(GitHost::GitLab, &part).unwrap();
        assert_eq!(warning, "This merge request is so large that GitLab sent only part of it (1 files). The AI did not see the rest.");
        assert!(!parse_mr_changes_json(r#"{"changes":[],"overflow":null}"#).unwrap().cut);
    }

    #[test]
    fn gitlab_config_polling_intervals_default_and_roundtrip() {
        let legacy_missing: GitLabConfig = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert_eq!(legacy_missing.effective_pipeline_poll_secs(false), 30);
        assert_eq!(legacy_missing.effective_pipeline_poll_secs(true), 15);
        assert_eq!(legacy_missing.mr_poll_secs, 0);
        assert_eq!(legacy_missing.issue_poll_secs, 0);

        let legacy_zero: GitLabConfig =
            serde_json::from_str(r#"{"enabled":true,"pipeline_poll_secs":0}"#).unwrap();
        assert_eq!(legacy_zero.effective_pipeline_poll_secs(false), 30);
        assert_eq!(legacy_zero.effective_pipeline_poll_secs(true), 15);

        let explicit_off = GitLabConfig {
            pipeline_poll_secs: 0,
            pipeline_poll_configured: true,
            ..GitLabConfig::default()
        };
        assert_eq!(explicit_off.effective_pipeline_poll_secs(false), 0);
        assert_eq!(explicit_off.effective_pipeline_poll_secs(true), 0);

        let custom = GitLabConfig {
            pipeline_poll_secs: 300,
            pipeline_poll_configured: true,
            mr_poll_secs: 60,
            issue_poll_secs: 300,
            ..GitLabConfig::default()
        };
        assert_eq!(custom.effective_pipeline_poll_secs(false), 300);
        assert_eq!(custom.effective_pipeline_poll_secs(true), 15);
        let encoded = serde_json::to_string(&custom).unwrap();
        let decoded: GitLabConfig = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, custom);
    }

    #[test]
    fn parses_git_remote_v_lines_and_handles_draft_mr_and_cache_expiry() {
        let lines = vec![
            "origin\tgit@gitlab.example.com:team/app.git (fetch)".to_string(),
            "origin\tgit@gitlab.example.com:team/app.git (push)".to_string(),
            "upstream https://gitlab.example.com/org/app.git (fetch)".to_string(),
        ];
        let parsed = parse_git_remote_v_lines(&lines);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, "origin");
        assert_eq!(parsed[0].1, "git@gitlab.example.com:team/app.git");
        assert_eq!(parsed[1].0, "upstream");

        let draft_mr: GitLabMergeRequest = serde_json::from_str(
            r#"{"iid":1,"title":"Test","state":"opened","draft":false,"work_in_progress":true,"source_branch":"a","target_branch":"main","web_url":""}"#,
        )
        .unwrap();
        assert!(draft_mr.is_draft());

        let mut cache = GitLabProjectCache::default();
        let proj = GitLabProject {
            host: GitHost::GitLab,
            id: 7,
            name: "app".into(),
            path_with_namespace: "team/app".into(),
            web_url: String::new(),
            ssh_url_to_repo: String::new(),
            http_url_to_repo: String::new(),
            default_branch: Some("main".into()),
            visibility: String::new(),
            description: None,
            open_issues_count: None,
            last_activity_at: String::new(),
        };
        cache.insert("https://gitlab.example.com", "team/app", proj);
        assert!(cache
            .get("https://gitlab.example.com", "team/app", Duration::from_secs(60))
            .is_some());
        assert!(cache
            .get("https://gitlab.example.com", "team/app", Duration::ZERO)
            .is_none());
        cache.forget_server("https://github.com");
        assert!(
            cache.get(" https://GitLab.example.com/ ", "team/app", Duration::from_secs(60)).is_some(),
            "one server, however it is written"
        );
        cache.forget_server("https://gitlab.example.com/");
        assert!(cache
            .get("https://gitlab.example.com", "team/app", Duration::from_secs(60))
            .is_none());
    }

    #[test]
    fn parses_ssh_urls_with_custom_ports_and_pipeline_statuses() {
        assert_eq!(
            parse_remote_host_and_path("ssh://git@gitlab.example.com:2222/group/sub/repo.git"),
            Some(("gitlab.example.com".into(), "group/sub/repo".into()))
        );
        assert_eq!(
            parse_remote_host_and_path("https://gitlab.example.com:8443/org/app.git"),
            Some(("gitlab.example.com".into(), "org/app".into()))
        );

        let raw = r#"[
            {"id":1,"status":"success","ref":"main","sha":"aaa","web_url":"","created_at":""},
            {"id":2,"status":"failed","ref":"main","sha":"bbb","web_url":"","created_at":""},
            {"id":3,"status":"running","ref":"feat","sha":"ccc","web_url":"","created_at":""},
            {"id":4,"status":"manual","ref":"feat","sha":"ddd","web_url":"","created_at":""}
        ]"#;
        let pipes: Vec<GitLabPipeline> = serde_json::from_str(raw).unwrap();
        assert_eq!(pipes.len(), 4);
        assert_eq!(pipes[0].status, "success");
        assert_eq!(pipes[1].status, "failed");
        assert_eq!(pipes[2].status, "running");
        assert_eq!(pipes[3].status, "manual");
    }

    #[test]
    fn pipeline_status_display_and_duration_formatting() {
        assert_eq!(pipeline_status_display("success").1, "Passed");
        assert_eq!(pipeline_status_display("failed").1, "Failed");
        assert_eq!(pipeline_status_display("running").1, "Running");
        assert_eq!(pipeline_status_display("waiting_for_resource").1, "Pending");
        assert_eq!(pipeline_status_display("canceled").1, "Canceled");
        assert_eq!(pipeline_status_display("skipped").1, "Skipped");
        assert_eq!(pipeline_status_display("manual").1, "Manual");
        assert_eq!(pipeline_status_display("created").1, "Created");
        assert_eq!(pipeline_status_display("weird").1, "Unknown");

        assert_eq!(format_duration_secs(None), "—");
        assert_eq!(format_duration_secs(Some(-5.0)), "—");
        assert_eq!(format_duration_secs(Some(f64::NAN)), "—");
        assert_eq!(format_duration_secs(Some(42.4)), "42s");
        assert_eq!(format_duration_secs(Some(125.0)), "2m 05s");
        assert_eq!(format_duration_secs(Some(3665.0)), "1h 01m");
    }

    #[test]
    fn gitlab_project_author_mr_and_issue_helper_methods() {
        let proj = GitLabProject {
            host: GitHost::GitLab,
            id: 1,
            name: "app".into(),
            path_with_namespace: "team/app".into(),
            web_url: "https://gitlab.example.com/team/app".into(),
            ssh_url_to_repo: "git@gitlab.example.com:team/app.git".into(),
            http_url_to_repo: "https://gitlab.example.com/team/app.git".into(),
            default_branch: Some("main".into()),
            visibility: "private".into(),
            description: None,
            open_issues_count: Some(3),
            last_activity_at: "2026-05-01T12:34:56Z".into(),
        };
        assert_eq!(proj.preferred_clone_url(), "git@gitlab.example.com:team/app.git");
        assert_eq!(proj.last_activity_date(), "2026-05-01");

        let http_only = GitLabProject {
            ssh_url_to_repo: "   ".into(),
            ..proj
        };
        assert_eq!(http_only.preferred_clone_url(), "https://gitlab.example.com/team/app.git");

        assert_eq!(
            GitLabAuthor {
                username: "alice".into(),
                name: "Alice".into()
            }
            .display_name(),
            "Alice (@alice)"
        );
        assert_eq!(
            GitLabAuthor {
                username: "bob".into(),
                name: String::new()
            }
            .display_name(),
            "@bob"
        );
        assert_eq!(GitLabAuthor::default().display_name(), "Unknown");

        let mr: GitLabMergeRequest = serde_json::from_str(
            r#"{"iid":9,"title":"Fix","state":"opened","draft":true,"source_branch":"f","target_branch":"main","web_url":"","assignees":[{"username":"Alice","name":"Alice"}]}"#,
        )
        .unwrap();
        assert!(mr.is_assigned_to("alice"));
        assert!(!mr.is_assigned_to("bob"));
        assert_eq!(mr.status_label(), "Draft");

        let issue: GitLabIssue = serde_json::from_str(
            r#"{"iid":4,"title":"Bug","state":"opened","web_url":"","assignees":[{"username":"bob","name":"Bob"}]}"#,
        )
        .unwrap();
        assert!(issue.is_open());
        assert!(issue.is_assigned_to("BOB"));

        // ANSI stripper should also clean 2-byte and 3-byte ESC sequences without stray chars
        assert_eq!(
            strip_ansi_codes("\x1b(B\x1b=\x1b[32mPASS\x1b[0m\x1b]0;title\x07"),
            "PASS"
        );
    }

    #[test]
    fn launchpad_buckets_dedup_and_project_paths() {
        let sample = sample_launchpad_data();
        assert_eq!(sample.merge_requests[0].project_path(), "core/desktop-client");
        assert_eq!(sample.merge_requests[0].launchpad_bucket("alex"), LaunchpadMrBucket::NeedsMyReview);
        assert_eq!(sample.merge_requests[1].launchpad_bucket("alex"), LaunchpadMrBucket::ReadyToMerge);
        assert_eq!(sample.merge_requests[2].launchpad_bucket("alex"), LaunchpadMrBucket::Draft);
        assert_eq!(sample.issues[0].project_path(), "core/desktop-client");
        assert!(sample.issues[0].is_assigned_to("alex"));
        assert!(sample.issues[1].is_authored_by("alex"));

        // Deduplication removes duplicates across scopes and preserves newest-first order.
        let dup = sample.merge_requests[0].clone();
        let merged = merge_unique_mrs(vec![
            vec![sample.merge_requests[2].clone(), dup.clone()],
            vec![dup, sample.merge_requests[1].clone()],
        ]);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].iid, 142);
        assert_eq!(merged[1].iid, 89);
        assert_eq!(merged[2].iid, 138);

        assert_eq!(
            sample.merge_requests[0].clone_url_fallback(),
            "https://gitlab.example.com/core/desktop-client.git"
        );
        let discussions = sample_mr_discussions(142);
        assert_eq!(discussions.len(), 2);
        assert_eq!(
            discussions[0].location_label().as_deref(),
            Some("src/workspace/diff.rs:148")
        );
        assert!(!discussions[0].is_resolved());
        assert!(discussions[1].is_resolved());
    }

    #[test]
    fn requests_are_read_only_and_keep_the_token_in_a_header() {
        use crate::test_server::TestServer;
        let server = TestServer::start(vec![
            (200, r#"{"id":7,"name":"app","path_with_namespace":"group/app"}"#.into()),
            (200, r#"[{"iid":3,"title":"Bug"}]"#.into()),
            (200, "[]".into()),
        ]);
        let project = fetch_project(&server.url, "test-token", "group/app").unwrap();
        assert_eq!(project.id, 7);
        assert_eq!(fetch_issues(&server.url, "test-token", 7, "bad&state").unwrap()[0].iid, 3);
        assert!(fetch_merge_requests(&server.url, "test-token", 7).unwrap().is_empty());
        let requests = server.requests();
        assert!(requests[0].starts_with("GET /api/v4/projects/group%2Fapp "));
        assert!(requests[1].contains("state=opened&"));
        for request in requests {
            assert!(request.starts_with("GET "));
            assert!(request.contains("PRIVATE-TOKEN: test-token\r\n"));
            assert!(!request.lines().next().unwrap().contains("test-token"));
        }
    }

    /// `count` JSON objects, numbered from `first`.
    fn page(first: usize, count: usize, item: impl Fn(usize) -> String) -> String {
        format!("[{}]", (first..first + count).map(item).collect::<Vec<_>>().join(","))
    }

    #[test]
    fn merge_request_comments_follow_pages_and_report_missing_ones() {
        use crate::test_server::TestServer;
        let mr = r#"{"iid":5,"title":"Change"}"#;
        let thread = |n: usize| format!(r#"{{"id":"d{n}","notes":[{{"id":{n},"body":"note {n}","author":{{"username":"a"}},"position":{{"new_path":"x.rs","new_line":{n}}}}}]}}"#);
        let event = r#"[{"id":"e","notes":[{"id":900,"body":"changed","system":true}]}]"#;
        let server = TestServer::start(vec![(200, mr.into()), (200, page(1, 100, thread)), (200, page(101, 100, thread)), (200, event.into())]);
        let detail = fetch_merge_request_detail(&server.url, "t", 7, 5).unwrap();
        assert_eq!((detail.discussions.len(), detail.notes.len(), detail.notes_complete), (200, 200, true));
        assert_eq!(detail.discussions[199].location_label().as_deref(), Some("x.rs:200"));
        assert!(server.requests()[2].contains("/discussions?per_page=100&page=2 "));

        let server = TestServer::start(vec![(200, mr.into()), (200, page(1, 100, thread)), (500, "down".into())]);
        let detail = fetch_merge_request_detail(&server.url, "t", 7, 5).unwrap();
        assert_eq!((detail.discussions.len(), detail.notes_complete), (100, false), "a failed page must not look complete");
        let server = TestServer::start(vec![(200, page(1, 100, thread)), (500, "down".into())]);
        assert!(fetch_merge_request_discussions(&server.url, "t", 7, 5).unwrap_err().contains("500"));

        // A server without threads still has plain comments.
        let note = |n: usize| format!(r#"{{"id":{n},"body":"note","author":{{"username":"a"}}}}"#);
        for (last, complete) in [((200, page(101, 1, note)), true), ((500, String::new()), false)] {
            let server = TestServer::start(vec![(200, mr.into()), (404, String::new()), (200, page(1, 100, note)), last]);
            let detail = fetch_merge_request_detail(&server.url, "t", 7, 5).unwrap();
            assert_eq!((detail.notes.len(), detail.notes_complete), (if complete { 101 } else { 100 }, complete));
            assert!(detail.discussions.is_empty());
        }
    }

    #[test]
    fn lists_follow_pages_and_a_server_that_never_ends_is_stopped() {
        use crate::test_server::TestServer;
        let item = |n: usize| format!(r#"{{"id":{n},"iid":{n},"title":"t","message":"m","name":"j","path_with_namespace":"g/p{n}"}}"#);
        let project = "/api/v4/projects/7";
        let endless = page(1, 100, item);
        let server = TestServer::with_routes(&[]);
        let paths = ["merge_requests", "issues", "pipelines", "pipelines/3/jobs", "merge_requests/5/commits"].map(|path| format!("{project}/{path}"));
        for path in &paths {
            server.route(path, 200, &endless);
        }
        server.route("/api/v4/projects", 200, &endless);
        let (url, t) = (server.url.as_str(), "t");
        assert_eq!(fetch_merge_requests(url, t, 7).unwrap().len(), 100, "each is listed once");
        assert_eq!(fetch_issues(url, t, 7, "opened").unwrap().len(), 100);
        assert_eq!(fetch_accessible_projects(url, t, "").unwrap().len(), 100);
        assert_eq!(fetch_pipelines(url, t, 7, Some("2026-01-01")).unwrap().len(), 500);
        assert_eq!(fetch_pipelines(url, t, 7, None).unwrap().len(), 100, "recent history is one page");
        assert!(fetch_pipeline_jobs(url, t, 7, 3).unwrap_err().contains("more pages than expected"));
        assert!(fetch_mr_commit_messages(url, t, 7, 5).unwrap_err().contains("more pages than expected"));
        assert_eq!([0, 1, 2, 3, 4].map(|n| server.hits(&paths[n])), [5, 5, 6, 5, 5]);
        // Each item was sent five times, so the length alone would not tell that the list is cut.
        assert!(fetch_merge_requests(url, t, 7).unwrap().cut && fetch_issues(url, t, 7, "opened").unwrap().cut);
        assert!(fetch_accessible_projects(url, t, "").unwrap().cut);
        assert!(fetch_pipelines(url, t, 7, Some("2026-01-01")).unwrap().cut);

        // GitLab names the next page, so a list that ends exactly at the limit is complete.
        server.set_last_page(5);
        assert!(!fetch_merge_requests(url, t, 7).unwrap().cut && !fetch_accessible_projects(url, t, "").unwrap().cut);
        assert_eq!(fetch_pipeline_jobs(url, t, 7, 3).unwrap().len(), 500);
        assert_eq!(fetch_mr_commit_messages(url, t, 7, 5).unwrap().len(), 500);
        server.set_last_page(6);
        assert!(fetch_issues(url, t, 7, "opened").unwrap().cut);
        assert!(fetch_pipeline_jobs(url, t, 7, 3).is_err());
        // Some servers send fewer items a page than asked for.
        server.set_last_page(3);
        server.route(&paths[3], 200, &page(1, 20, item));
        assert_eq!(fetch_pipeline_jobs(url, t, 7, 3).unwrap().len(), 60);
        for request in server.requests() {
            assert!(!request.contains("?&"), "{request}");
        }

        let server = TestServer::start(vec![(200, page(1, 100, item)), (200, page(101, 3, item)), (200, page(1, 100, item)), (500, String::new())]);
        assert_eq!(fetch_pipeline_jobs(&server.url, t, 7, 3).unwrap().len(), 103);
        assert!(fetch_merge_requests(&server.url, t, 7).unwrap_err().contains("500"));

        let server = TestServer::start(vec![(200, item(1)), (200, page(1, 100, item)), (500, String::new())]);
        let detail = fetch_issue_detail(&server.url, t, 7, 1).unwrap();
        assert_eq!((detail.notes.len(), detail.notes_complete), (100, false));
    }

    #[test]
    fn launchpad_says_which_parts_are_missing() {
        use crate::test_server::TestServer;
        let server = TestServer::with_routes(&[("/api/v4/user", r#"{"id":1,"username":"sam"}"#), ("/api/v4/issues", "[]")]);
        let list = "/api/v4/merge_requests";
        server.route(list, 200, r#"[{"iid":5,"project_id":7,"title":"Change"}]"#);
        assert_eq!(fetch_launchpad(&server.url, "t").unwrap().problem, None);
        server.route(&format!("{list}?state=opened&scope=all&reviewer_username=sam"), 403, "");
        let data = fetch_launchpad(&server.url, "t").unwrap();
        assert_eq!(data.merge_requests.len(), 1);
        assert!(data.problem.unwrap().contains("read_api"));
        server.route(list, 500, "");
        server.route("/api/v4/issues", 500, "");
        let error = fetch_launchpad(&server.url, "t").unwrap_err();
        assert_eq!(error.matches("500").count(), 1, "each reason is given once: {error}");
    }

    #[test]
    fn merge_requests_from_forks_are_recognized() {
        let fork = |projects: &str| parse_merge_request_json(&format!(r#"{{"iid":5,"project_id":7,"title":"t"{projects}}}"#)).unwrap().from_fork;
        assert!(!fork(""));
        assert!(!fork(r#","source_project_id":7,"target_project_id":7"#));
        assert!(fork(r#","source_project_id":9,"target_project_id":7"#));
        assert!(fork(r#","source_project_id":null,"target_project_id":7"#), "the fork was deleted");
        let list = parse_merge_requests_json(r#"[{"iid":5,"title":"t","source_project_id":9,"target_project_id":7}]"#).unwrap();
        assert!(list[0].from_fork);
    }

    #[test]
    fn the_newest_pipeline_counts_even_when_an_old_one_ran_again() {
        let list = parse_pipelines_json(r#"[{"id":1,"status":"failed","updated_at":"2026-02-01"},{"id":2,"status":"success","updated_at":"2026-01-01"}]"#).unwrap();
        assert_eq!(main_pipeline(&list).unwrap().id, 2);
        assert!(ci_status_is_finished("manual") && !ci_status_is_finished("created"));
        assert!(job_has_run("success") && !job_has_run("manual") && !job_has_run("skipped"));
    }

    #[test]
    fn an_explanation_gets_the_threads_with_their_authors() {
        let project = parse_project_json(r#"{"id":7,"name":"app","path_with_namespace":"group/app"}"#).unwrap();
        let mr = parse_merge_request_json(r#"{"iid":5,"title":"Change"}"#).unwrap();
        let mut detail = GitLabMrDetail { mr, notes: Vec::new(), notes_complete: true, discussions: sample_mr_discussions(142) };
        let (context, _) = format_mr_explanation_input(&project, &detail, &[], None);
        assert!(context.contains("- Alex Rivera (@alex) on src/workspace/diff.rs:148 (unresolved): Should we"), "{context}");
        assert!(context.contains("\n  - Reply from Sam Patel (@sam) (unresolved): Good catch"), "{context}");
        for note in detail.discussions.iter_mut().flat_map(|discussion| &mut discussion.notes) {
            note.system = true;
        }
        assert!(format_mr_explanation_input(&project, &detail, &[], None).0.ends_with("No comments available."));
        let some = Listing::new(vec!["First".to_string()], true);
        let (context, _) = format_mr_explanation_input(&project, &detail, &[], Some(&some));
        assert!(context.contains("Commit messages: Only the first 1 are listed. There are more.\n\n- First"), "{context}");
        detail.discussions.clear();
        assert!(format_mr_explanation_input(&project, &detail, &[], None).0.ends_with("No comments available."));
        detail.notes = parse_mr_notes_json(r#"[{"id":1,"body":"Nice","author":{"username":"sam"}}]"#).unwrap();
        assert!(format_mr_explanation_input(&project, &detail, &[], None).0.ends_with("- @sam: Nice"));
    }

    #[test]
    fn each_server_has_its_own_token() {
        let account = |url: &str| keychain_account(GitHost::GitLab, url).unwrap();
        assert_eq!(account("https://GitLab.tokens.test:443/"), "gitlab.tokens.test");
        assert_eq!(account("http://GitLab.tokens.test:8080"), "http://gitlab.tokens.test:8080");
        let servers = ["https://t.test", "http://t.test", "https://t.test:8443", "https://t.test/a", "https://t.test/b", "http://t.test:8080"];
        let accounts: std::collections::HashSet<String> = servers.map(account).into();
        assert_eq!(accounts.len(), servers.len());

        // An earlier version kept the token by host name.
        let server = "http://moved.test:8080";
        keychain::save(GitHost::GitLab, "moved.test", "old").unwrap();
        assert_eq!(load_token_keychain(GitHost::GitLab, server).unwrap(), None);
        assert!(move_old_token(GitHost::GitLab, server).unwrap());
        assert_eq!(load_token_keychain(GitHost::GitLab, server).unwrap().as_deref(), Some("old"));
        assert_eq!(load_token_keychain(GitHost::GitLab, "https://moved.test").unwrap(), None);
        assert!(!move_old_token(GitHost::GitLab, server).unwrap());
        assert!(!move_old_token(GitHost::GitLab, "https://moved.test").unwrap());
        // The settings are saved once, also when there was nothing to move.
        let mut preferences = crate::Preferences::default();
        assert!(preferences.give_tokens_own_entries());
        assert!(preferences.gitlab.own_token_entry && preferences.github.own_token_entry);
        assert!(!preferences.give_tokens_own_entries());
    }

    #[test]
    fn request_failures_explain_the_cause() {
        use crate::test_server::TestServer;
        for (status, expected) in [(301, "redirected"), (401, "401"), (403, "read_api"), (404, "not found"), (500, "HTTP 500: broken")] {
            let server = TestServer::start(vec![(status, "broken".into())]);
            let error = fetch_current_user(&server.url, "test-token").unwrap_err();
            assert!(error.contains(expected), "{status}: {error}");
            assert!(!error.contains("test-token"));
        }
        let server = TestServer::start(vec![(200, "<html>".into())]);
        assert!(fetch_current_user(&server.url, "t").unwrap_err().contains("Unexpected GitLab user response"));
        assert!(fetch_current_user(&server.url, "\r\n").unwrap_err().contains("No GitLab"));
        let server = TestServer::start(vec![(200, r#"{"id":1,"username":"sam"}"#.into())]);
        fetch_current_user(&server.url, "a\u{1}b\tc\nd").unwrap();
        assert!(server.requests()[0].contains("PRIVATE-TOKEN: abcd\r\n"));
    }

    #[test]
    fn launchpad_issues_are_merged_once_and_newest_first() {
        let issue = |iid: u64, updated: &str| {
            parse_issue_json(&format!(r#"{{"iid":{iid},"project_id":1,"title":"t","updated_at":"{updated}"}}"#)).unwrap()
        };
        let merged = merge_unique_issues(vec![
            vec![issue(1, "2026-01-01"), issue(2, "2026-03-01")],
            vec![issue(1, "2026-01-01"), issue(3, "2026-02-01")],
        ]);
        assert_eq!(merged.iter().map(|issue| issue.iid).collect::<Vec<_>>(), [2, 3, 1]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn keychain_arguments_cannot_add_a_second_command() {
        assert_eq!(escape_security_arg("a\"b\\c\nquit\r"), r#""a\"b\\cquit""#);
        assert_eq!(keychain_account(GitHost::GitLab, "https://GitLab.example.com/").unwrap(), "gitlab.example.com");
    }
}
