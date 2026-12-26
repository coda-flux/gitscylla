//! What GitLab and GitHub have in common: one account type that sends each request to the right
//! service. Both services fill the data types in `gitlab.rs`, so every screen works with either.

use crate::gitlab::{self, *};
use crate::github;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GitHost {
    #[default]
    GitLab,
    GitHub,
}

impl GitHost {
    pub const ALL: [Self; 2] = [Self::GitLab, Self::GitHub];

    pub fn name(self) -> &'static str {
        match self {
            Self::GitLab => "GitLab",
            Self::GitHub => "GitHub",
        }
    }

    /// The host behind a "GitLab" or "GitHub" tab, or `None` for the other tabs.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|host| host.name() == name)
    }

    pub fn default_server_url(self) -> &'static str {
        match self {
            Self::GitLab => gitlab::DEFAULT_SERVER_URL,
            Self::GitHub => github::DEFAULT_SERVER_URL,
        }
    }

    /// A note for a list of repositories to browse, when it does not hold all of them.
    pub fn browse_note(self, found: &Listing<GitLabProject>) -> Option<String> {
        let kind = if self == Self::GitLab { "projects" } else { "repositories" };
        found.cut.then(|| format!("Only the most recently active {kind} are shown. Search to find others."))
    }

    /// "Merge Request" or "Pull Request".
    pub fn request_title(self) -> &'static str {
        match self {
            Self::GitLab => "Merge Request",
            Self::GitHub => "Pull Request",
        }
    }

    /// "merge request" or "pull request".
    pub fn request(self) -> &'static str {
        match self {
            Self::GitLab => "merge request",
            Self::GitHub => "pull request",
        }
    }

    /// The mark each service puts before a request number.
    pub fn sigil(self) -> char {
        match self {
            Self::GitLab => '!',
            Self::GitHub => '#',
        }
    }

    pub fn pipeline(self) -> &'static str {
        match self {
            Self::GitLab => "pipeline",
            Self::GitHub => "workflow run",
        }
    }

    pub fn project(self) -> &'static str {
        match self {
            Self::GitLab => "project",
            Self::GitHub => "repository",
        }
    }

    pub fn normalize_server_url(self, raw: &str) -> Result<String, String> {
        match self {
            Self::GitLab => gitlab::normalize_server_url(raw),
            Self::GitHub => github::normalize_server_url(raw),
        }
    }
}

/// A project on its service. GitLab finds it by number, GitHub by `owner/name`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectRef {
    pub id: u64,
    pub path: String,
}

impl ProjectRef {
    /// Whether requests to `host` can find the project.
    pub fn is_known(&self, host: GitHost) -> bool {
        match host {
            GitHost::GitLab => self.id != 0,
            GitHost::GitHub => self.path.contains('/'),
        }
    }

    /// Whether both name the same project on `host`.
    pub fn is_same(&self, other: &Self, host: GitHost) -> bool {
        self.is_known(host)
            && match host {
                GitHost::GitLab => self.id == other.id,
                GitHost::GitHub => self.path.eq_ignore_ascii_case(&other.path),
            }
    }
}

impl From<&GitLabProject> for ProjectRef {
    fn from(project: &GitLabProject) -> Self {
        Self { id: project.id, path: project.path_with_namespace.clone() }
    }
}

/// The part of a list that was loaded.
#[derive(Clone, Debug)]
pub struct Listing<T> {
    items: Vec<T>,
    /// The server has more.
    pub cut: bool,
}

impl<T> Listing<T> {
    pub fn new(items: Vec<T>, cut: bool) -> Self {
        Self { items, cut }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// A note for a list of merge or pull requests, or issues, that is not complete.
    pub fn note(&self) -> Option<String> {
        self.cut.then(|| format!("Only the {} most recently updated are shown.", self.items.len()))
    }
}

impl<T> Default for Listing<T> {
    fn default() -> Self {
        Self::new(Vec::new(), false)
    }
}

impl<T> std::ops::Deref for Listing<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.items
    }
}

impl<T> IntoIterator for Listing<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

/// A signed-in server. Every request only reads.
#[derive(Clone)]
pub struct Account {
    pub host: GitHost,
    pub server_url: String,
    pub token: String,
}

/// Sends a call to the service this account belongs to.
macro_rules! by_host {
    ($account:ident, $gitlab:ident($($a:expr),*), $github:ident($($b:expr),*)) => {
        match $account.host {
            GitHost::GitLab => gitlab::$gitlab(&$account.server_url, &$account.token $(, $a)*),
            GitHost::GitHub => github::$github(&$account.server_url, &$account.token $(, $b)*),
        }
    };
}

impl Account {
    /// Uses the token saved for this server.
    pub fn saved(host: GitHost, server_url: &str) -> Result<Self, String> {
        let server_url = host
            .normalize_server_url(server_url)
            .map_err(|_| format!("Invalid {} server URL", host.name()))?;
        let token = gitlab::load_token_keychain(host, &server_url)?
            .ok_or_else(|| format!("Connect your {} account in Preferences → Integrations first.", host.name()))?;
        Ok(Self { host, server_url, token })
    }

    pub fn user(&self) -> Result<GitLabUser, String> {
        by_host!(self, fetch_current_user(), fetch_current_user())
    }

    pub fn project_at(&self, path: &str) -> Result<GitLabProject, String> {
        by_host!(self, fetch_project(path), fetch_project(path))
    }

    pub fn project(&self, project: &ProjectRef) -> Result<GitLabProject, String> {
        by_host!(self, fetch_project_by_id(project.id), fetch_project(&project.path))
    }

    pub fn projects(&self, search: &str) -> Result<Listing<GitLabProject>, String> {
        by_host!(self, fetch_accessible_projects(search), fetch_accessible_projects(search))
    }

    pub fn merge_requests(&self, project: &ProjectRef) -> Result<Listing<GitLabMergeRequest>, String> {
        by_host!(self, fetch_merge_requests(project.id), fetch_pull_requests(&project.path))
    }

    pub fn merge_request(&self, project: &ProjectRef, iid: u64) -> Result<GitLabMrDetail, String> {
        by_host!(self, fetch_merge_request_detail(project.id, iid), fetch_pull_request_detail(&project.path, iid))
    }

    pub fn discussions(&self, project: &ProjectRef, iid: u64) -> Result<Vec<GitLabDiscussion>, String> {
        by_host!(self, fetch_merge_request_discussions(project.id, iid), fetch_discussions(&project.path, iid))
    }

    pub fn changes(&self, project: &ProjectRef, iid: u64) -> Result<Listing<GitLabMrChange>, String> {
        by_host!(self, fetch_merge_request_changes(project.id, iid), fetch_changes(&project.path, iid))
    }

    pub fn commit_messages(&self, project: &ProjectRef, iid: u64) -> Result<Listing<String>, String> {
        by_host!(self, fetch_mr_commit_messages(project.id, iid), fetch_commit_messages(&project.path, iid))
    }

    /// GitHub cannot list only what changed since a time, so it always returns its newest runs.
    pub fn pipelines(&self, project: &ProjectRef, updated_after: Option<&str>) -> Result<Listing<GitLabPipeline>, String> {
        by_host!(self, fetch_pipelines(project.id, updated_after), fetch_runs(&project.path))
    }

    pub fn pipeline(&self, project: &ProjectRef, id: u64) -> Result<GitLabPipeline, String> {
        by_host!(self, fetch_pipeline(project.id, id), fetch_run(&project.path, id))
    }

    pub fn jobs(&self, project: &ProjectRef, pipeline: u64) -> Result<Vec<GitLabJob>, String> {
        by_host!(self, fetch_pipeline_jobs(project.id, pipeline), fetch_jobs(&project.path, pipeline))
    }

    pub fn job_log(&self, project: &ProjectRef, job: u64) -> Result<String, String> {
        by_host!(self, fetch_job_trace(project.id, job), fetch_job_log(&project.path, job))
    }

    /// `state` is "opened" or "closed".
    pub fn issues(&self, project: &ProjectRef, state: &str) -> Result<Listing<GitLabIssue>, String> {
        by_host!(self, fetch_issues(project.id, state), fetch_issues(&project.path, state))
    }

    pub fn issue(&self, project: &ProjectRef, iid: u64) -> Result<GitLabIssueDetail, String> {
        by_host!(self, fetch_issue_detail(project.id, iid), fetch_issue_detail(&project.path, iid))
    }

    pub fn launchpad(&self) -> Result<GitLabLaunchpadData, String> {
        by_host!(self, fetch_launchpad(), fetch_launchpad())
    }
}
