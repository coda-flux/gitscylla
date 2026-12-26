//! GitLab and GitHub account, project detection, merge request, pipeline, and issue actions on `App`.

use crate::git_host::{Account, GitHost, ProjectRef};
use crate::*;

impl App {
    pub(crate) fn account(&self, host: GitHost) -> &HostAccount {
        match host {
            GitHost::GitLab => &self.gitlab_account,
            GitHost::GitHub => &self.github_account,
        }
    }

    pub(crate) fn account_mut(&mut self, host: GitHost) -> &mut HostAccount {
        match host {
            GitHost::GitLab => &mut self.gitlab_account,
            GitHost::GitHub => &mut self.github_account,
        }
    }

    pub(crate) fn enabled_hosts(&self) -> Vec<GitHost> {
        GitHost::ALL.into_iter().filter(|host| self.session.preferences.host(*host).enabled).collect()
    }

    pub(crate) fn any_host_enabled(&self) -> bool {
        !self.enabled_hosts().is_empty()
    }

    /// The service the open repository's project is on.
    pub(crate) fn repo_host(&self) -> Option<GitHost> {
        match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Detecting(remote)
            | gitlab::GitLabRepoState::Connected { remote, .. }
            | gitlab::GitLabRepoState::Error { remote, .. } => Some(remote.host),
            _ => None,
        }
    }

    pub(crate) fn repo_project(&self) -> Option<(GitHost, ProjectRef)> {
        match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => Some((project.host, project.as_ref().into())),
            _ => None,
        }
    }

    /// The account for the open repository's project, once it is connected.
    fn repo_account(&self) -> Option<(Account, ProjectRef)> {
        let (host, project) = self.repo_project()?;
        Some((self.saved_account(host).ok()?, project))
    }

    pub(crate) fn saved_account(&self, host: GitHost) -> Result<Account, String> {
        Account::saved(host, &self.session.preferences.host(host).server_url)
    }

    /// Asks the server who the saved token belongs to.
    fn look_up_username(&mut self, host: GitHost) {
        if self.account(host).user_rx.is_some() {
            return;
        }
        let Ok(account) = self.saved_account(host) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.account_mut(host).user_rx = Some(rx);
        std::thread::spawn(move || {
            let user = account.user();
            let _ = tx.send((account.server_url, user));
        });
    }

    pub(crate) fn load_account_status(&mut self, host: GitHost) {
        let server_url = self.session.preferences.host(host).server_url.clone();
        let account = self.account_mut(host);
        if account.keychain_checked_url == server_url {
            return;
        }
        account.has_saved_token = matches!(gitlab::load_token_keychain(host, &server_url), Ok(Some(_)));
        account.keychain_checked_url = server_url;
    }

    fn set_token_status(&mut self, host: GitHost, server_url: &str, saved: bool) {
        let account = self.account_mut(host);
        account.has_saved_token = saved;
        account.keychain_checked_url = server_url.into();
    }

    /// Opens Preferences at the settings for one service.
    pub(crate) fn open_integration(&mut self, host: GitHost) {
        self.open_preferences();
        self.prefs_section = "Integrations";
        self.integration_host = host;
        self.load_account_status(host);
    }

    pub(crate) fn clear_gitlab_repo_runtime(&mut self) {
        self.gitlab_bg_rx = None;
        self.gitlab_mrs.clear();
        self.gitlab_mrs_loading = false;
        self.gitlab_mrs_error = None;
        self.gitlab_mrs_bg_rx = None;
        self.gitlab_mr_viewer = None;
        self.gitlab_mr_detail_rx = None;
        self.gitlab_pipelines_by_sha.clear();
        self.gitlab_push_pipeline_checks.clear();
        self.gitlab_pipelines_bg_rx = None;
        self.gitlab_pipeline_viewer = None;
        self.gitlab_pipeline_jobs_rx = None;
        self.gitlab_job_log_rx = None;
        self.gitlab_issues.clear();
        self.gitlab_issues_loading = false;
        self.gitlab_issues_error = None;
        self.gitlab_issues_bg_rx = None;
        self.gitlab_issue_viewer = None;
        self.gitlab_issue_detail_rx = None;
    }

    /// Launchpad belongs to one account, so it is dropped when the account or server may change.
    fn clear_launchpad(&mut self) {
        self.launchpad_data = None;
        self.launchpad_loading = false;
        self.launchpad_error = None;
        self.launchpad_last_updated = None;
        self.launchpad_rx = None;
        self.launchpad_selected_mr = None;
        self.launchpad_mr_discussions.clear();
        self.launchpad_mr_discussions_loading = None;
        self.launchpad_mr_discussions_error = None;
        self.launchpad_mr_discussions_rx = None;
        self.launchpad_clone_url_rx = None;
    }

    fn reload_launchpad(&mut self) {
        self.clear_launchpad();
        if self.tab == "Launchpad" {
            self.fetch_launchpad(true);
        }
    }

    /// Turning a service off also removes what it had already loaded.
    pub(crate) fn toggle_host(&mut self, host: GitHost) {
        let config = self.session.preferences.host_mut(host);
        config.enabled = !config.enabled;
        self.save();
        self.reload_launchpad();
        self.host_changed(host, false);
    }

    /// Call after `host` was connected, changed or left. What came from the other service stays.
    fn host_changed(&mut self, host: GitHost, force_refresh: bool) {
        let open = self.repo_host();
        let same_repo = self.real() && self.gitlab_repo_checked_root == self.repo.root;
        let unaffected = same_repo
            && open.is_some_and(|open| open != host)
            && self.matching_remotes().first().map(|remote| remote.host) == open;
        if unaffected {
            if self.gitlab_mr_viewer.take_if(|viewer| viewer.mr.host == host).is_some() {
                self.gitlab_mr_detail_rx = None;
            }
            if self.gitlab_issue_viewer.take_if(|viewer| viewer.issue.host == host).is_some() {
                self.gitlab_issue_detail_rx = None;
            }
            return;
        }
        // These can be open from Launchpad.
        let request = self.gitlab_mr_viewer.take_if(|viewer| viewer.mr.host != host);
        let request = request.map(|viewer| (viewer, self.gitlab_mr_detail_rx.take()));
        let issue = self.gitlab_issue_viewer.take_if(|viewer| viewer.issue.host != host);
        let issue = issue.map(|viewer| (viewer, self.gitlab_issue_detail_rx.take()));
        self.detect_gitlab_project(force_refresh);
        if let Some((viewer, rx)) = request {
            self.gitlab_mr_viewer = Some(viewer);
            self.gitlab_mr_detail_rx = rx;
        }
        if let Some((viewer, rx)) = issue {
            self.gitlab_issue_viewer = Some(viewer);
            self.gitlab_issue_detail_rx = rx;
        }
    }

    fn account_error(&mut self, host: GitHost, error: String) {
        self.account_mut(host).test_status = Some((false, error.clone()));
        self.notice = error;
        self.error = true;
    }

    /// Checks the server address and saves it in its usual form.
    fn normalize_host_url(&mut self, host: GitHost) -> Option<String> {
        let config = self.session.preferences.host_mut(host);
        match host.normalize_server_url(&config.server_url) {
            Ok(url) => {
                config.server_url.clone_from(&url);
                Some(url)
            }
            Err(error) => {
                self.account_error(host, error);
                None
            }
        }
    }

    pub(crate) fn save_host_token(&mut self, host: GitHost) {
        let previous_url = self.session.preferences.host(host).server_url.clone();
        let Some(server_url) = self.normalize_host_url(host) else {
            return;
        };
        let name = host.name();
        let token = self.account(host).token_input.trim().to_string();
        let (token, message) = if token.is_empty() {
            let Ok(Some(saved)) = gitlab::load_token_keychain(host, &server_url) else {
                self.account_error(host, format!("Enter a {name} Personal Access Token first"));
                return;
            };
            (saved, format!("{name} settings saved"))
        } else {
            if let Err(error) = gitlab::save_token_keychain(host, &server_url, &token) {
                self.account_error(host, error);
                return;
            }
            (token, format!("Saved {name} settings (token stored securely in macOS Keychain)"))
        };

        let account = self.account_mut(host);
        account.token_input.clear();
        account.has_saved_token = true;
        account.keychain_checked_url.clone_from(&server_url);
        account.user_rx = None;
        account.browse_rx = None;
        account.browse_loading = false;
        account.browse_loaded = false;
        account.browse_projects.clear();
        account.test_status = Some((true, message));
        let tested = account
            .last_tested_user
            .clone()
            .filter(|tested| tested.server_url.eq_ignore_ascii_case(&server_url) && tested.token == token);
        let config = self.session.preferences.host_mut(host);
        config.enabled = true;
        // The token or the server may be another one now, so an older name does not count.
        let (username, display_name) = tested.map_or((None, None), |tested| (Some(tested.username), tested.name));
        config.connected_username = username;
        config.connected_name = display_name;
        if config.connected_username.is_none() {
            self.look_up_username(host);
        }
        self.gitlab_cache.forget_server(&previous_url);
        self.gitlab_cache.forget_server(&server_url);
        self.notice = format!("{name} settings saved");
        self.error = false;
        self.save();
        self.reload_launchpad();
        self.host_changed(host, true);
    }

    pub(crate) fn clear_host_token(&mut self, host: GitHost) {
        let server_url = self.session.preferences.host(host).server_url.clone();
        let _ = gitlab::delete_token_keychain(host, &server_url);
        let name = host.name();
        self.gitlab_cache.forget_server(&server_url);
        *self.account_mut(host) = HostAccount {
            keychain_checked_url: server_url,
            test_status: Some((true, format!("Disconnected from {name} and removed Keychain token"))),
            ..HostAccount::default()
        };
        let config = self.session.preferences.host_mut(host);
        config.enabled = false;
        config.connected_username = None;
        config.connected_name = None;
        self.reload_launchpad();
        self.host_changed(host, false);
        self.notice = format!("Disconnected from {name}");
        self.error = false;
        self.save();
    }

    pub(crate) fn test_host_connection(&mut self, host: GitHost, cx: &mut Context<Self>) {
        if self.account(host).testing {
            return;
        }
        let Some(server_url) = self.normalize_host_url(host) else {
            return;
        };
        let name = host.name();
        let typed_token = self.account(host).token_input.trim().to_string();
        let token_was_typed = !typed_token.is_empty();
        let token = if token_was_typed {
            typed_token
        } else {
            match gitlab::load_token_keychain(host, &server_url) {
                Ok(Some(saved)) => saved,
                Ok(None) => {
                    self.account_error(host, format!("Enter a {name} Personal Access Token to test the connection"));
                    return;
                }
                Err(error) => {
                    self.account_error(host, error);
                    return;
                }
            }
        };

        let state = self.account_mut(host);
        state.testing = true;
        state.test_status = None;
        self.notice = format!("Testing read-only connection to {server_url}…");
        self.error = false;
        let account = Account { host, server_url: server_url.clone(), token: token.clone() };
        cx.spawn(async move |app, cx| {
            let res = cx.background_executor().spawn(async move { account.user() }).await;
            let _ = app.update(cx, |app, cx| {
                app.account_mut(host).testing = false;
                match res {
                    Ok(user) => {
                        let display_name = Some(user.name.clone()).filter(|name| !name.trim().is_empty());
                        let display = match &display_name {
                            Some(display_name) => format!("{display_name} (@{})", user.username),
                            None => format!("@{}", user.username),
                        };
                        let message = if token_was_typed {
                            app.notice = format!("{name} test succeeded as @{} (not saved yet)", user.username);
                            format!("Test succeeded (read-only) as {display} — click Save to keep it")
                        } else {
                            let config = app.session.preferences.host_mut(host);
                            config.connected_username = Some(user.username.clone());
                            config.connected_name.clone_from(&display_name);
                            app.notice = format!("{name} connected as @{}", user.username);
                            format!("Connected (read-only) as {display}")
                        };
                        app.error = false;
                        let account = app.account_mut(host);
                        account.test_status = Some((true, message));
                        account.last_tested_user = Some(TestedUser { server_url, token, username: user.username, name: display_name });
                    }
                    Err(error) => app.account_error(host, error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn has_associated_gitlab_repo(&self) -> bool {
        matches!(
            self.gitlab_repo_state,
            gitlab::GitLabRepoState::Detecting(_)
                | gitlab::GitLabRepoState::Connected { .. }
                | gitlab::GitLabRepoState::Error { .. }
        ) || !self.gitlab_pipelines_by_sha.is_empty()
    }

    /// The remotes on the connected services, the one the repository belongs to first.
    fn matching_remotes(&self) -> Vec<gitlab::DetectedRemote> {
        let mut remotes = gitlab::parse_git_remote_v_lines(&self.repo.remotes);
        if remotes.is_empty() {
            remotes = self
                .repo
                .remotes
                .iter()
                .filter_map(|r| r.split_whitespace().next())
                .map(|name| (name.to_string(), git::remote_url(&self.repo.root, name)))
                .filter(|(_, url)| !url.trim().is_empty())
                .collect();
        }
        let mut matches: Vec<gitlab::DetectedRemote> = self
            .enabled_hosts()
            .into_iter()
            .filter_map(|host| {
                gitlab::detect_matching_remote(host, &remotes, &self.session.preferences.host(host).server_url)
            })
            .collect();
        // A repository can be on both services. Its origin is the one it belongs to.
        matches.sort_by_key(|remote| remote.remote_name != "origin");
        matches
    }

    pub(crate) fn detect_gitlab_project(&mut self, force_refresh: bool) {
        if !self.real() {
            self.gitlab_repo_checked_root.clear();
            self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
            self.clear_gitlab_repo_runtime();
            return;
        }
        self.gitlab_repo_checked_root = self.repo.root.clone();
        if !self.any_host_enabled() {
            self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
            self.clear_gitlab_repo_runtime();
            return;
        }
        let matches = self.matching_remotes();
        self.clear_gitlab_repo_runtime();
        self.gitlab_repo_state = if matches.is_empty() {
            gitlab::GitLabRepoState::NoMatchingRemote
        } else {
            gitlab::GitLabRepoState::NotConfigured
        };

        let mut signed_in = None;
        for remote in matches {
            let server_url = self.session.preferences.host(remote.host).server_url.clone();
            if !force_refresh {
                if let Some(cached) =
                    self.gitlab_cache.get(&server_url, &remote.project_path, gitlab::PROJECT_CACHE_TTL)
                {
                    self.gitlab_repo_state =
                        gitlab::GitLabRepoState::Connected { remote, project: Box::new(cached) };
                    self.fetch_gitlab_merge_requests();
                    self.fetch_gitlab_pipelines();
                    self.fetch_gitlab_issues();
                    return;
                }
            }
            let token = gitlab::load_token_keychain(remote.host, &server_url);
            if let Ok(token) = &token {
                self.set_token_status(remote.host, &server_url, token.is_some());
            }
            match token {
                Ok(Some(token)) => {
                    signed_in = Some((Account { host: remote.host, server_url, token }, remote));
                    break;
                }
                Ok(None) => {}
                Err(message) => {
                    self.gitlab_repo_state = gitlab::GitLabRepoState::Error { remote, message };
                    return;
                }
            }
        }
        let Some((account, matched)) = signed_in else {
            return;
        };

        let root = self.repo.root.clone();
        let remote_for_bg = matched.clone();
        let path_for_status = matched.project_path.clone();
        self.gitlab_repo_state = gitlab::GitLabRepoState::Detecting(matched);
        if force_refresh {
            self.notice = format!("Refreshing {} {} {path_for_status}…", account.host.name(), account.host.project());
            self.error = false;
            self.start_gitlab_refresh_toast(format!("Checking {path_for_status}…"));
        }
        let (tx, rx) = mpsc::channel();
        self.gitlab_bg_rx = Some(rx);
        std::thread::spawn(move || {
            let res = account.project_at(&remote_for_bg.project_path);
            let _ = tx.send((root, remote_for_bg, res));
        });
    }

    pub(crate) fn fetch_gitlab_merge_requests(&mut self) {
        let Some((account, project)) = self.repo_account() else {
            return;
        };
        let root = self.repo.root.clone();
        self.gitlab_last_mr_poll = std::time::Instant::now();
        self.gitlab_mrs_loading = true;
        self.gitlab_mrs_error = None;
        let (tx, rx) = mpsc::channel();
        self.gitlab_mrs_bg_rx = Some(rx);
        let host = account.host;
        std::thread::spawn(move || {
            let res = account.merge_requests(&project);
            let _ = tx.send((root, res));
        });
        if self.session.preferences.host(host).connected_username.is_none() {
            self.look_up_username(host);
        }
    }

    pub(crate) fn activate_doc_tab(&mut self, tab: DocTab) {
        self.settings = false;
        self.editing = None;
        self.hovered_tab = None;
        self.tab = tab.key().into();
    }

    pub(crate) fn doc_tab_is_open(&self, tab: DocTab) -> bool {
        match tab {
            DocTab::GitLabMr => self.gitlab_mr_viewer.is_some(),
            DocTab::GitLabPipeline => self.gitlab_pipeline_viewer.is_some(),
            DocTab::GitLabIssue => self.gitlab_issue_viewer.is_some(),
            DocTab::AiResult => self.ai_result_tab.is_some(),
        }
    }

    /// Opens one from the open repository's project.
    pub(crate) fn open_gitlab_mr(&mut self, mr: gitlab::GitLabMergeRequest) {
        if let Some((_, project)) = self.repo_project() {
            self.open_gitlab_mr_in_project(project, mr);
        }
    }

    pub(crate) fn open_gitlab_mr_in_project(
        &mut self,
        project: ProjectRef,
        mr: gitlab::GitLabMergeRequest,
    ) {
        self.activate_doc_tab(DocTab::GitLabMr);
        self.gitlab_mr_viewer = Some(GitLabMrViewerState {
            project,
            mr,
            loading: true,
            detail: None,
            error: None,
            active_tab: "Overview",
            changes: None,
            shown_rows: HashMap::new(),
            change_list: Default::default(),
            changes_error: None,
            changes_rx: None,
            ai_rx: None,
            overview_list: Default::default(),
        });
        self.load_gitlab_mr();
    }

    /// Loads the open request again. What is shown stays until the new version is there.
    pub(crate) fn refresh_gitlab_mr(&mut self) {
        self.load_gitlab_mr();
        // Changes that were never asked for are loaded when their tab is opened.
        if self.gitlab_mr_viewer.as_ref().is_some_and(|viewer| viewer.changes.is_some() || viewer.changes_error.is_some()) {
            self.load_gitlab_mr_changes();
        }
    }

    fn load_gitlab_mr(&mut self) {
        let Some(viewer) = self.gitlab_mr_viewer.as_mut() else {
            return;
        };
        viewer.loading = true;
        viewer.error = None;
        let (host, project, iid) = (viewer.mr.host, viewer.project.clone(), viewer.mr.iid);
        self.gitlab_mr_detail_rx = None;
        let account = match self.account_for(host, &project, host.request()) {
            Ok(account) => account,
            Err(error) => {
                if let Some(v) = self.gitlab_mr_viewer.as_mut() {
                    v.loading = false;
                    v.error = Some(error);
                }
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_mr_detail_rx = Some(rx);
        std::thread::spawn(move || {
            let res = account.merge_request(&project, iid);
            let _ = tx.send(((host, project), iid, res));
        });
    }

    fn account_for(&self, host: GitHost, project: &ProjectRef, item: &str) -> Result<Account, String> {
        if !project.is_known(host) {
            return Err(format!(
                "{} did not say which {} this {item} is in, so its details cannot be loaded. Open it in the browser instead.",
                host.name(),
                host.project(),
            ));
        }
        self.saved_account(host)
    }

    pub(crate) fn show_gitlab_mr_changes(&mut self) {
        let Some(viewer) = self.gitlab_mr_viewer.as_mut() else {
            return;
        };
        if !viewer.project.is_known(viewer.mr.host) {
            return;
        }
        viewer.active_tab = "Changes";
        if viewer.changes.is_none() {
            self.load_gitlab_mr_changes();
        }
    }

    fn load_gitlab_mr_changes(&mut self) {
        let Some(viewer) = self.gitlab_mr_viewer.as_mut() else {
            return;
        };
        if viewer.changes_rx.is_some() {
            return;
        }
        viewer.changes_error = None;
        let (host, project, iid) = (viewer.mr.host, viewer.project.clone(), viewer.mr.iid);
        let server_url = &self.session.preferences.host(host).server_url;
        let account = match Account::saved(host, server_url) {
            Ok(account) => account,
            Err(error) => {
                viewer.changes_error = Some(error);
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        viewer.changes_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(account.changes(&project, iid));
        });
    }

    /// Loads the open request as it is now, for an AI request. The tab then shows the same version.
    pub(crate) fn load_request_for_ai(
        &mut self,
    ) -> Option<impl FnOnce() -> Result<(Account, LoadedRequest), String> + Send + 'static> {
        let viewer = self.gitlab_mr_viewer.as_mut()?;
        let (host, project, iid) = (viewer.mr.host, viewer.project.clone(), viewer.mr.iid);
        let server_url = self.session.preferences.host(host).server_url.clone();
        let (tx, rx) = mpsc::channel();
        viewer.ai_rx = Some(rx);
        Some(move || {
            let account = Account::saved(host, &server_url)?;
            let loaded = (account.merge_request(&project, iid)?, account.changes(&project, iid)?);
            let _ = tx.send(loaded.clone());
            Ok((account, loaded))
        })
    }

    pub(crate) fn has_active_gitlab_pipelines(&self) -> bool {
        self.gitlab_pipelines_by_sha
            .values()
            .flatten()
            .any(|p| !gitlab::ci_status_is_finished(&p.status))
            || self
                .gitlab_pipeline_viewer
                .as_ref()
                .is_some_and(|v| !gitlab::ci_status_is_finished(&v.pipeline.status))
    }

    pub(crate) fn fetch_gitlab_pipelines(&mut self) {
        if self.gitlab_pipelines_bg_rx.is_some() {
            return;
        }
        self.gitlab_last_pipeline_poll = std::time::Instant::now();
        let Some((account, project)) = self.repo_account() else {
            return;
        };
        // When any pipeline is actively running/pending, fetch a fresh full page 1
        // so GitLab's `updated_after` filter can never miss an intermediate status change.
        let updated_after = if self.has_active_gitlab_pipelines() {
            None
        } else {
            self.gitlab_pipelines_by_sha
                .values()
                .flatten()
                .map(|pipeline| pipeline.updated_at.as_str())
                .filter(|timestamp| !timestamp.is_empty())
                .max()
                .map(str::to_owned)
        };
        let root = self.repo.root.clone();
        let open = self.gitlab_pipeline_viewer.as_ref().map(|viewer| &viewer.pipeline);
        let open = open.filter(|pipeline| !gitlab::ci_status_is_finished(&pipeline.status)).map(|pipeline| pipeline.id);
        let (tx, rx) = mpsc::channel();
        self.gitlab_pipelines_bg_rx = Some(rx);
        std::thread::spawn(move || {
            let res = account.pipelines(&project, updated_after.as_deref());
            // The list holds only the newest changes, so an open pipeline can be missing.
            let open = open
                .filter(|id| res.as_ref().is_ok_and(|list| !list.iter().any(|pipeline| pipeline.id == *id)))
                .and_then(|id| account.pipeline(&project, id).ok());
            let _ = tx.send((root, res, open));
        });
    }

    pub(crate) fn open_gitlab_pipeline(&mut self, pipeline: gitlab::GitLabPipeline) {
        if !matches!(self.gitlab_repo_state, gitlab::GitLabRepoState::Connected { .. }) {
            return;
        }
        self.gitlab_pipeline_jobs_rx = None;
        self.gitlab_job_log_rx = None;
        self.activate_doc_tab(DocTab::GitLabPipeline);
        self.gitlab_pipeline_viewer = Some(GitLabPipelineViewerState {
            pipeline,
            loading_jobs: true,
            final_jobs_loaded: false,
            jobs: Vec::new(),
            jobs_error: None,
            selected_job: None,
            loading_log: false,
            log_lines: None,
            log_list: Default::default(),
            log_error: None,
        });
        self.fetch_open_gitlab_pipeline_jobs();
    }

    pub(crate) fn fetch_open_gitlab_pipeline_jobs(&mut self) {
        if self.gitlab_pipeline_jobs_rx.is_some() {
            return;
        }
        let Some(viewer) = self.gitlab_pipeline_viewer.as_ref() else {
            return;
        };
        if viewer.final_jobs_loaded {
            return;
        }
        let Some((host, project)) = self.repo_project() else {
            return;
        };
        let pipeline_id = viewer.pipeline.id;
        // A request started before completion may still return an in-progress snapshot.
        let pipeline_was_finished = gitlab::ci_status_is_finished(&viewer.pipeline.status);
        self.gitlab_last_jobs_poll = std::time::Instant::now();
        let account = match self.saved_account(host) {
            Ok(account) => account,
            Err(error) => {
                if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
                    v.loading_jobs = false;
                    v.jobs_error = Some(error);
                }
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_pipeline_jobs_rx = Some(rx);
        std::thread::spawn(move || {
            let res = account.jobs(&project, pipeline_id);
            let _ = tx.send(((host, project), pipeline_id, pipeline_was_finished, res));
        });
    }

    pub(crate) fn select_gitlab_job(&mut self, job: gitlab::GitLabJob) {
        if self.repo_project().is_none() {
            return;
        }
        if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
            v.selected_job = Some(job);
            v.log_lines = None;
            v.log_list = crate::panels::LongList::from_the_end();
            v.log_error = None;
            self.load_gitlab_job_log();
        }
    }

    /// Loads the log of the selected job. One that is already shown stays until the new one is there.
    pub(crate) fn load_gitlab_job_log(&mut self) {
        let Some((host, project)) = self.repo_project() else {
            return;
        };
        let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() else {
            return;
        };
        let Some(job_id) = viewer.selected_job.as_ref().map(|job| job.id) else {
            return;
        };
        viewer.loading_log = viewer.log_lines.is_none();
        let account = match self.saved_account(host) {
            Ok(account) => account,
            Err(error) => {
                if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
                    v.loading_log = false;
                    v.log_error = Some(error);
                }
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_job_log_rx = Some(rx);
        std::thread::spawn(move || {
            let res = account.job_log(&project, job_id);
            let _ = tx.send(((host, project), job_id, res));
        });
    }

    pub(crate) fn fetch_gitlab_issues(&mut self) {
        let Some((account, project)) = self.repo_account() else {
            return;
        };
        let state = if self.gitlab_issues_filter == "Closed" {
            "closed"
        } else {
            "opened"
        };
        let root = self.repo.root.clone();
        self.gitlab_last_issue_poll = std::time::Instant::now();
        self.gitlab_issues_loading = true;
        self.gitlab_issues_error = None;
        let (tx, rx) = mpsc::channel();
        self.gitlab_issues_bg_rx = Some(rx);
        std::thread::spawn(move || {
            let res = account.issues(&project, state);
            let _ = tx.send((root, state, res));
        });
    }

    /// Opens one from the open repository's project.
    pub(crate) fn open_gitlab_issue(&mut self, issue: gitlab::GitLabIssue) {
        if let Some((_, project)) = self.repo_project() {
            self.open_gitlab_issue_in_project(project, issue);
        }
    }

    pub(crate) fn open_gitlab_issue_in_project(
        &mut self,
        project: ProjectRef,
        issue: gitlab::GitLabIssue,
    ) {
        self.activate_doc_tab(DocTab::GitLabIssue);
        self.gitlab_issue_viewer = Some(GitLabIssueViewerState {
            project,
            issue,
            loading: true,
            detail: None,
            error: None,
            list: Default::default(),
        });
        self.load_gitlab_issue();
    }

    /// Loads the open issue. What is shown stays until the new version is there.
    pub(crate) fn load_gitlab_issue(&mut self) {
        let Some(viewer) = self.gitlab_issue_viewer.as_mut() else {
            return;
        };
        viewer.loading = true;
        viewer.error = None;
        let (host, project, iid) = (viewer.issue.host, viewer.project.clone(), viewer.issue.iid);
        self.gitlab_issue_detail_rx = None;
        let account = match self.account_for(host, &project, "issue") {
            Ok(account) => account,
            Err(error) => {
                if let Some(v) = self.gitlab_issue_viewer.as_mut() {
                    v.loading = false;
                    v.error = Some(error);
                }
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_issue_detail_rx = Some(rx);
        std::thread::spawn(move || {
            let res = account.issue(&project, iid);
            let _ = tx.send(((host, project), iid, res));
        });
    }

    /// Loads the repositories to browse, unless that already happened.
    pub(crate) fn browse_host_if_needed(&mut self, host: GitHost, search: &str) {
        self.load_account_status(host);
        let account = self.account(host);
        let wanted = (account.browse_loaded || account.browse_loading) && account.browse_search == search.trim();
        if account.has_saved_token && !wanted {
            self.fetch_browse_projects(host, search);
        }
    }

    /// Searches for what is typed in the Clone dialog.
    pub(crate) fn search_projects_to_clone(&mut self, host: GitHost) {
        let search = self.dialog.as_ref().map(|dialog| dialog.clone_repo_search.clone());
        self.fetch_browse_projects(host, &search.unwrap_or_default());
    }

    pub(crate) fn fetch_browse_projects(&mut self, host: GitHost, search: &str) {
        let server_url = self.session.preferences.host(host).server_url.clone();
        let search = search.trim().to_string();
        let account = Account::saved(host, &server_url);
        if account.is_ok() {
            self.set_token_status(host, &server_url, true);
        } else if matches!(gitlab::load_token_keychain(host, &server_url), Ok(None)) {
            // It was removed outside the app.
            self.set_token_status(host, &server_url, false);
        }
        let state = self.account_mut(host);
        let account = match account {
            Ok(account) => account,
            Err(error) => {
                state.browse_error = Some(error);
                return;
            }
        };
        state.browse_search.clone_from(&search);
        state.browse_loading = true;
        state.browse_error = None;
        let (tx, rx) = mpsc::channel();
        state.browse_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(account.projects(&search));
        });
    }
}
