//! GitLab account, project detection, merge request, pipeline, and issue actions on `App`.

use crate::*;

impl App {
    pub(crate) fn load_gitlab_keychain_status(&mut self) {
        let server_url = self.session.preferences.gitlab.server_url.clone();
        if self.gitlab_keychain_checked_url == server_url {
            return;
        }
        self.gitlab_keychain_checked_url = server_url.clone();
        self.gitlab_has_saved_token = matches!(gitlab::load_token_keychain(&server_url), Ok(Some(_)));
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

    /// Turning GitLab off also removes what it had already loaded.
    pub(crate) fn toggle_gitlab(&mut self) {
        let enabled = !self.session.preferences.gitlab.enabled;
        self.session.preferences.gitlab.enabled = enabled;
        self.save();
        self.reload_launchpad();
        self.detect_gitlab_project(false);
    }

    pub(crate) fn save_gitlab_token(&mut self) {
        let prev_url = self.session.preferences.gitlab.server_url.clone();
        let server_url = match gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url) {
            Ok(url) => url,
            Err(err) => {
                self.gitlab_test_status = Some((false, err.clone()));
                self.notice = err;
                self.error = true;
                return;
            }
        };
        self.session.preferences.gitlab.server_url = server_url.clone();
        let url_changed = !prev_url.eq_ignore_ascii_case(&server_url);
        let token = self.gitlab_token_input.trim().to_string();
        if token.is_empty() {
            let has_existing = matches!(gitlab::load_token_keychain(&server_url), Ok(Some(_)));
            if has_existing {
                self.gitlab_has_saved_token = true;
                self.gitlab_keychain_checked_url = server_url.clone();
                self.session.preferences.gitlab.enabled = true;
                if let Some((tested_url, user, name)) = self.gitlab_last_tested_user.as_ref() {
                    if tested_url.eq_ignore_ascii_case(&server_url) {
                        self.session.preferences.gitlab.connected_username = Some(user.clone());
                        self.session.preferences.gitlab.connected_name = name.clone();
                    } else if url_changed {
                        self.session.preferences.gitlab.connected_username = None;
                        self.session.preferences.gitlab.connected_name = None;
                    }
                } else if url_changed {
                    self.session.preferences.gitlab.connected_username = None;
                    self.session.preferences.gitlab.connected_name = None;
                }
                self.gitlab_cache.clear();
                self.gitlab_browse_loaded = false;
                self.gitlab_browse_projects.clear();
                self.gitlab_test_status = Some((true, "GitLab settings saved".into()));
                self.notice = "GitLab settings saved".into();
                self.error = false;
                self.save();
                self.reload_launchpad();
                self.detect_gitlab_project(true);
                return;
            }
            self.gitlab_test_status = Some((false, "Enter a GitLab Personal Access Token first".into()));
            self.notice = "Enter a GitLab Personal Access Token first".into();
            self.error = true;
            return;
        }
        match gitlab::save_token_keychain(&server_url, &token) {
            Ok(()) => {
                self.gitlab_token_input.clear();
                self.gitlab_has_saved_token = true;
                self.gitlab_keychain_checked_url = server_url.clone();
                self.session.preferences.gitlab.enabled = true;
                if let Some((tested_url, user, name)) = self.gitlab_last_tested_user.as_ref() {
                    if tested_url.eq_ignore_ascii_case(&server_url) {
                        self.session.preferences.gitlab.connected_username = Some(user.clone());
                        self.session.preferences.gitlab.connected_name = name.clone();
                    } else if url_changed {
                        self.session.preferences.gitlab.connected_username = None;
                        self.session.preferences.gitlab.connected_name = None;
                    }
                } else if url_changed {
                    self.session.preferences.gitlab.connected_username = None;
                    self.session.preferences.gitlab.connected_name = None;
                }
                self.gitlab_cache.clear();
                self.gitlab_browse_loaded = false;
                self.gitlab_browse_projects.clear();
                self.gitlab_test_status = Some((
                    true,
                    "Saved GitLab settings (token stored securely in macOS Keychain)".into(),
                ));
                self.notice = "GitLab settings saved".into();
                self.error = false;
                self.save();
                self.reload_launchpad();
                self.detect_gitlab_project(true);
            }
            Err(err) => {
                self.gitlab_test_status = Some((false, err.clone()));
                self.notice = err;
                self.error = true;
            }
        }
    }

    pub(crate) fn clear_gitlab_token(&mut self) {
        let server_url = self.session.preferences.gitlab.server_url.clone();
        let _ = gitlab::delete_token_keychain(&server_url);
        self.gitlab_token_input.clear();
        self.gitlab_has_saved_token = false;
        self.gitlab_keychain_checked_url = server_url;
        self.session.preferences.gitlab.enabled = false;
        self.session.preferences.gitlab.connected_username = None;
        self.session.preferences.gitlab.connected_name = None;
        self.gitlab_last_tested_user = None;
        self.gitlab_test_status = Some((true, "Disconnected from GitLab and removed Keychain token".into()));
        self.gitlab_cache.clear();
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
        self.gitlab_browse_projects.clear();
        self.gitlab_browse_loading = false;
        self.gitlab_browse_error = None;
        self.gitlab_browse_loaded = false;
        self.gitlab_browse_rx = None;
        self.clear_launchpad();
        self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
        self.notice = "Disconnected from GitLab".into();
        self.error = false;
        self.save();
    }

    pub(crate) fn test_gitlab_connection(&mut self, cx: &mut Context<Self>) {
        if self.gitlab_testing {
            return;
        }
        let server_url = match gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url) {
            Ok(url) => url,
            Err(err) => {
                self.gitlab_test_status = Some((false, err.clone()));
                self.notice = err;
                self.error = true;
                return;
            }
        };
        self.session.preferences.gitlab.server_url = server_url.clone();
        let typed_token = self.gitlab_token_input.trim().to_string();
        let token_was_typed = !typed_token.is_empty();
        let token = if token_was_typed {
            typed_token
        } else {
            match gitlab::load_token_keychain(&server_url) {
                Ok(Some(saved)) => saved,
                Ok(None) => {
                    let msg = "Enter a GitLab Personal Access Token (read_api scope) to test connection".to_string();
                    self.gitlab_test_status = Some((false, msg.clone()));
                    self.notice = msg;
                    self.error = true;
                    return;
                }
                Err(err) => {
                    self.gitlab_test_status = Some((false, err.clone()));
                    self.notice = err;
                    self.error = true;
                    return;
                }
            }
        };

        self.gitlab_testing = true;
        self.gitlab_test_status = None;
        self.notice = format!("Testing read-only connection to {server_url}…");
        self.error = false;
        cx.spawn(async move |app, cx| {
            let url_for_bg = server_url.clone();
            let tok_for_bg = token.clone();
            let res = cx
                .background_executor()
                .spawn(async move { gitlab::fetch_current_user(&url_for_bg, &tok_for_bg) })
                .await;
            let _ = app.update(cx, |app, cx| {
                app.gitlab_testing = false;
                match res {
                    Ok(user) => {
                        let clean_name = if user.name.trim().is_empty() {
                            None
                        } else {
                            Some(user.name.clone())
                        };
                        app.gitlab_last_tested_user = Some((
                            server_url.clone(),
                            user.username.clone(),
                            clean_name.clone(),
                        ));
                        let display = if user.name.trim().is_empty() {
                            format!("@{}", user.username)
                        } else {
                            format!("{} (@{})", user.name, user.username)
                        };
                        if token_was_typed {
                            app.gitlab_test_status = Some((
                                true,
                                format!(
                                    "Test succeeded (read-only) as {display} — click Save to keep it"
                                ),
                            ));
                            app.notice = format!("GitLab test succeeded as @{} (not saved yet)", user.username);
                            app.error = false;
                        } else {
                            app.session.preferences.gitlab.connected_username = Some(user.username.clone());
                            app.session.preferences.gitlab.connected_name = clean_name;
                            app.gitlab_test_status = Some((
                                true,
                                format!("Connected (read-only) as {display}"),
                            ));
                            app.notice = format!("GitLab connected as @{}", user.username);
                            app.error = false;
                        }
                    }
                    Err(err) => {
                        app.gitlab_test_status = Some((false, err.clone()));
                        app.notice = err;
                        app.error = true;
                    }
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

    pub(crate) fn detect_gitlab_project(&mut self, force_refresh: bool) {
        if !self.real() {
            self.gitlab_repo_checked_root.clear();
            self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
            self.clear_gitlab_repo_runtime();
            return;
        }
        self.gitlab_repo_checked_root = self.repo.root.clone();
        if !self.session.preferences.gitlab.enabled {
            self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
            self.clear_gitlab_repo_runtime();
            return;
        }
        let server_url = match gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url) {
            Ok(url) => url,
            Err(_) => {
                self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
                self.clear_gitlab_repo_runtime();
                return;
            }
        };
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
        let Some(matched) = gitlab::detect_matching_remote(&remotes, &server_url) else {
            self.gitlab_repo_state = gitlab::GitLabRepoState::NoMatchingRemote;
            self.clear_gitlab_repo_runtime();
            return;
        };

        if !force_refresh {
            if let Some(cached) =
                self.gitlab_cache
                    .get(&server_url, &matched.project_path, gitlab::PROJECT_CACHE_TTL)
            {
                self.clear_gitlab_repo_runtime();
                self.gitlab_repo_state = gitlab::GitLabRepoState::Connected {
                    remote: matched,
                    project: Box::new(cached),
                };
                self.fetch_gitlab_merge_requests();
                self.fetch_gitlab_pipelines();
                self.fetch_gitlab_issues();
                return;
            }
        }

        let token = match gitlab::load_token_keychain(&server_url) {
            Ok(Some(tok)) => {
                self.gitlab_has_saved_token = true;
                self.gitlab_keychain_checked_url = server_url.clone();
                tok
            }
            Ok(None) => {
                self.gitlab_has_saved_token = false;
                self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
                self.clear_gitlab_repo_runtime();
                return;
            }
            Err(err) => {
                self.clear_gitlab_repo_runtime();
                self.gitlab_repo_state = gitlab::GitLabRepoState::Error {
                    remote: matched,
                    message: err,
                };
                return;
            }
        };

        let root = self.repo.root.clone();
        let remote_for_bg = matched.clone();
        let path_for_status = matched.project_path.clone();
        self.clear_gitlab_repo_runtime();
        self.gitlab_repo_state = gitlab::GitLabRepoState::Detecting(matched);
        if force_refresh {
            self.notice = format!("Refreshing GitLab project {path_for_status}…");
            self.error = false;
            self.start_gitlab_refresh_toast(format!("Checking {path_for_status}…"));
        }
        let (tx, rx) = mpsc::channel();
        self.gitlab_bg_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_project(&server_url, &token, &remote_for_bg.project_path);
            let _ = tx.send((root, remote_for_bg, res));
        });
    }

    pub(crate) fn fetch_gitlab_merge_requests(&mut self) {
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            return;
        };
        let root = self.repo.root.clone();
        self.gitlab_last_mr_poll = std::time::Instant::now();
        self.gitlab_mrs_loading = true;
        self.gitlab_mrs_error = None;
        let (tx, rx) = mpsc::channel();
        self.gitlab_mrs_bg_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_merge_requests(&server_url, &token, project_id);
            let _ = tx.send((root, res));
        });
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

    pub(crate) fn open_gitlab_mr(&mut self, mr: gitlab::GitLabMergeRequest) {
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        self.open_gitlab_mr_in_project(project_id, mr);
    }

    pub(crate) fn open_gitlab_mr_in_project(
        &mut self,
        project_id: u64,
        mr: gitlab::GitLabMergeRequest,
    ) {
        let iid = mr.iid;
        self.activate_doc_tab(DocTab::GitLabMr);
        self.gitlab_mr_viewer = Some(GitLabMrViewerState {
            project_id,
            mr,
            loading: true,
            detail: None,
            error: None,
            active_tab: "Overview",
            changes: None,
            changes_error: None,
            changes_rx: None,
        });
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            if let Some(v) = self.gitlab_mr_viewer.as_mut() {
                v.loading = false;
                v.error = Some("Invalid GitLab server URL".into());
            }
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            if let Some(v) = self.gitlab_mr_viewer.as_mut() {
                v.loading = false;
                v.error = Some("No GitLab token saved in Keychain".into());
            }
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_mr_detail_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_merge_request_detail(&server_url, &token, project_id, iid);
            let _ = tx.send((project_id, iid, res));
        });
    }

    pub(crate) fn show_gitlab_mr_changes(&mut self) {
        let Some(viewer) = self.gitlab_mr_viewer.as_mut() else {
            return;
        };
        let project_id = viewer.project_id;
        if project_id == 0 {
            return;
        }
        viewer.active_tab = "Changes";
        if viewer.changes.is_some() || viewer.changes_rx.is_some() {
            return;
        }

        viewer.changes_error = None;
        let credentials = gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
            .and_then(|server_url| {
                let token = gitlab::load_token_keychain(&server_url)?
                    .ok_or_else(|| "No GitLab token saved in Keychain".to_string())?;
                Ok((server_url, token))
            });
        let (server_url, token) = match credentials {
            Ok(credentials) => credentials,
            Err(error) => {
                viewer.changes_error = Some(error);
                return;
            }
        };
        let iid = viewer.mr.iid;
        let (tx, rx) = mpsc::channel();
        viewer.changes_rx = Some(rx);
        std::thread::spawn(move || {
            let result = gitlab::fetch_merge_request_changes(&server_url, &token, project_id, iid);
            let _ = tx.send(result);
        });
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
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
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
        let (tx, rx) = mpsc::channel();
        self.gitlab_pipelines_bg_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_pipelines(&server_url, &token, project_id, updated_after.as_deref());
            let _ = tx.send((root, res));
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
            log_text: None,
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
        let gitlab::GitLabRepoState::Connected { project, .. } = &self.gitlab_repo_state else {
            return;
        };
        let project_id = project.id;
        let pipeline_id = viewer.pipeline.id;
        // A request started before completion may still return an in-progress snapshot.
        let pipeline_was_finished = gitlab::ci_status_is_finished(&viewer.pipeline.status);
        self.gitlab_last_jobs_poll = std::time::Instant::now();
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
                v.loading_jobs = false;
                v.jobs_error = Some("Invalid GitLab server URL".into());
            }
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
                v.loading_jobs = false;
                v.jobs_error = Some("No GitLab token saved in Keychain".into());
            }
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_pipeline_jobs_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_pipeline_jobs(&server_url, &token, project_id, pipeline_id);
            let _ = tx.send((project_id, pipeline_id, pipeline_was_finished, res));
        });
    }

    pub(crate) fn select_gitlab_job(&mut self, job: gitlab::GitLabJob) {
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        let job_id = job.id;
        if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
            v.selected_job = Some(job);
            v.loading_log = true;
            v.log_text = None;
            v.log_error = None;
        } else {
            return;
        }
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
                v.loading_log = false;
                v.log_error = Some("Invalid GitLab server URL".into());
            }
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
                v.loading_log = false;
                v.log_error = Some("No GitLab token saved in Keychain".into());
            }
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_job_log_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_job_trace(&server_url, &token, project_id, job_id);
            let _ = tx.send((project_id, job_id, res));
        });
    }

    pub(crate) fn fetch_gitlab_issues(&mut self) {
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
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
            let res = gitlab::fetch_issues(&server_url, &token, project_id, state);
            let _ = tx.send((root, state, res));
        });
    }

    pub(crate) fn open_gitlab_issue(&mut self, issue: gitlab::GitLabIssue) {
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        self.open_gitlab_issue_in_project(project_id, issue);
    }

    pub(crate) fn open_gitlab_issue_in_project(
        &mut self,
        project_id: u64,
        issue: gitlab::GitLabIssue,
    ) {
        let iid = issue.iid;
        self.activate_doc_tab(DocTab::GitLabIssue);
        self.gitlab_issue_viewer = Some(GitLabIssueViewerState {
            project_id,
            issue,
            loading: true,
            detail: None,
            error: None,
        });
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            if let Some(v) = self.gitlab_issue_viewer.as_mut() {
                v.loading = false;
                v.error = Some("Invalid GitLab server URL".into());
            }
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            if let Some(v) = self.gitlab_issue_viewer.as_mut() {
                v.loading = false;
                v.error = Some("No GitLab token saved in Keychain".into());
            }
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_issue_detail_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_issue_detail(&server_url, &token, project_id, iid);
            let _ = tx.send((project_id, iid, res));
        });
    }

    pub(crate) fn fetch_gitlab_browse_projects(&mut self) {
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            self.gitlab_browse_error = Some("Invalid GitLab server URL".into());
            return;
        };
        let token = match gitlab::load_token_keychain(&server_url) {
            Ok(Some(tok)) => {
                self.gitlab_has_saved_token = true;
                self.gitlab_keychain_checked_url = server_url.clone();
                tok
            }
            Ok(None) => {
                self.gitlab_has_saved_token = false;
                self.gitlab_browse_error = Some(
                    "Connect your GitLab account in Preferences → Integrations first.".into(),
                );
                return;
            }
            Err(err) => {
                self.gitlab_browse_error = Some(err);
                return;
            }
        };
        let search = self.repo_search.trim().to_string();
        self.gitlab_browse_loading = true;
        self.gitlab_browse_error = None;
        let (tx, rx) = mpsc::channel();
        self.gitlab_browse_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_accessible_projects(&server_url, &token, &search);
            let _ = tx.send(res);
        });
    }

}
