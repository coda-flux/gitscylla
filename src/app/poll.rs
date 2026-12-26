//! Background task, GitLab, GitHub, and Launchpad polling loop on `App`.

use crate::*;

const LOST: &str = "The request stopped unexpectedly. Try again.";

impl App {
    pub(crate) fn poll_gitlab_timers(&mut self) -> bool {
        let host = self.repo_host().unwrap_or_default();
        if !self.session.preferences.host(host).enabled
            || self.repo.root != self.gitlab_repo_checked_root
            || !matches!(
                self.gitlab_repo_state,
                gitlab::GitLabRepoState::Connected { .. }
            )
        {
            return false;
        }
        let has_active_pipelines = self.has_active_gitlab_pipelines();
        let cfg = self.session.preferences.host(host);
        let pipe_secs = cfg.effective_pipeline_poll_secs(has_active_pipelines);
        let mr_secs = cfg.mr_poll_secs;
        let issue_secs = cfg.issue_poll_secs;
        let mut started = false;

        let now = std::time::Instant::now();
        let push_check_due = self
            .gitlab_push_pipeline_checks
            .last()
            .is_some_and(|deadline| *deadline <= now);
        let pipeline_poll_due = pipe_secs > 0
            && self.gitlab_last_pipeline_poll.elapsed() >= Duration::from_secs(pipe_secs);
        if self.gitlab_pipelines_bg_rx.is_none() && (push_check_due || pipeline_poll_due) {
            self.gitlab_push_pipeline_checks.retain(|deadline| *deadline > now);
            self.fetch_gitlab_pipelines();
            started = true;
        }
        if pipe_secs > 0
            && self
                .gitlab_pipeline_viewer
                .as_ref()
                .is_some_and(|viewer| !viewer.final_jobs_loaded)
            && self.gitlab_pipeline_jobs_rx.is_none()
            && self.gitlab_last_jobs_poll.elapsed() >= Duration::from_secs(pipe_secs)
        {
            self.fetch_open_gitlab_pipeline_jobs();
            started = true;
        }
        if mr_secs > 0
            && self.gitlab_mrs_bg_rx.is_none()
            && self.gitlab_last_mr_poll.elapsed() >= Duration::from_secs(mr_secs)
        {
            self.fetch_gitlab_merge_requests();
            started = true;
        }
        if issue_secs > 0
            && self.gitlab_issues_bg_rx.is_none()
            && self.gitlab_last_issue_poll.elapsed() >= Duration::from_secs(issue_secs)
        {
            self.fetch_gitlab_issues();
            started = true;
        }
        started
    }

    pub(crate) fn has_pending_gitlab_work(&self) -> bool {
        self.gitlab_bg_rx.is_some()
            || self.gitlab_mrs_bg_rx.is_some()
            || self.gitlab_mr_detail_rx.is_some()
            || self.gitlab_mr_viewer.as_ref().is_some_and(|viewer| viewer.changes_rx.is_some() || viewer.ai_rx.is_some())
            || self.gitlab_pipelines_bg_rx.is_some()
            || self.gitlab_pipeline_jobs_rx.is_some()
            || self.gitlab_job_log_rx.is_some()
            || self.gitlab_issues_bg_rx.is_some()
            || self.gitlab_issue_detail_rx.is_some()
            || GitHost::ALL.into_iter().any(|host| self.account(host).browse_rx.is_some() || self.account(host).user_rx.is_some())
            || self.launchpad_rx.is_some()
            || self.launchpad_mr_discussions_rx.is_some()
            || self.launchpad_clone_url_rx.is_some()
            || (self.real() && self.repo.root != self.gitlab_repo_checked_root)
    }

    pub(crate) fn poll(&mut self) -> bool {
        let now = std::time::Instant::now();
        let prev_toasts = self.toasts.len();
        self.toasts.retain(|t| {
            t.variant == ToastVariant::Loading
                || now.duration_since(t.created_at).as_millis() < u128::from(t.duration_ms)
        });
        let changed = self.toasts.len() != prev_toasts || !self.toasts.is_empty();
        let mut gitlab_changed = false;
        if let Some(rx) = self.gitlab_bg_rx.as_ref() {
            match rx.try_recv() {
                Ok((root, remote, res)) => {
                    self.gitlab_bg_rx = None;
                    gitlab_changed = true;
                    if root == self.repo.root {
                        match res {
                            Ok(project) => {
                                self.gitlab_cache.insert(
                                    &self.session.preferences.host(remote.host).server_url,
                                    &remote.project_path,
                                    project.clone(),
                                );
                                self.gitlab_repo_state = gitlab::GitLabRepoState::Connected {
                                    remote,
                                    project: Box::new(project),
                                };
                                self.fetch_gitlab_merge_requests();
                                self.fetch_gitlab_pipelines();
                                self.fetch_gitlab_issues();
                                self.update_gitlab_refresh_toast();
                            }
                            Err(message) => {
                                let err_copy = message.clone();
                                self.gitlab_repo_state = gitlab::GitLabRepoState::Error {
                                    remote,
                                    message,
                                };
                                self.gitlab_mrs.clear();
                                self.gitlab_mrs_loading = false;
                                self.gitlab_pipelines_by_sha.clear();
                                self.gitlab_issues.clear();
                                self.gitlab_issues_loading = false;
                                self.fail_gitlab_refresh_toast(err_copy);
                            }
                        }
                    } else if let Some(prog) = self.gitlab_refresh_progress.take() {
                        self.toasts.retain(|t| t.id != prog.toast_id);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_bg_rx = None;
                    gitlab_changed = true;
                    if let gitlab::GitLabRepoState::Detecting(remote) = &self.gitlab_repo_state {
                        self.gitlab_repo_state =
                            gitlab::GitLabRepoState::Error { remote: remote.clone(), message: LOST.into() };
                    }
                    self.fail_gitlab_refresh_toast(LOST.into());
                }
            }
        }
        if let Some(rx) = self.gitlab_mrs_bg_rx.as_ref() {
            match rx.try_recv() {
                Ok((root, res)) => {
                    self.gitlab_mrs_bg_rx = None;
                    self.gitlab_mrs_loading = false;
                    gitlab_changed = true;
                    if root == self.repo.root {
                        match res {
                            Ok(mrs) => {
                                self.gitlab_mrs = mrs;
                                self.gitlab_mrs_error = None;
                            }
                            Err(err) => self.gitlab_mrs_error = Some(err),
                        }
                        self.finish_refresh_part(self.gitlab_mrs_error.clone(), |part| part.mrs_done = true);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_mrs_bg_rx = None;
                    self.gitlab_mrs_loading = false;
                    self.gitlab_mrs_error = Some(LOST.into());
                    gitlab_changed = true;
                    self.finish_refresh_part(Some(LOST.into()), |part| part.mrs_done = true);
                }
            }
        }
        if let Some(rx) = self.gitlab_mr_detail_rx.as_ref() {
            match rx.try_recv() {
                Ok(((host, project), iid, res)) => {
                    self.gitlab_mr_detail_rx = None;
                    gitlab_changed = true;
                    if let Some(viewer) = self.gitlab_mr_viewer.as_mut() {
                        if viewer.mr.host == host && viewer.project == project && viewer.mr.iid == iid {
                            viewer.loading = false;
                            match res {
                                Ok(detail) => viewer.show_detail(detail),
                                Err(err) => {
                                    viewer.error = Some(err);
                                }
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_mr_detail_rx = None;
                    gitlab_changed = true;
                    if let Some(viewer) = self.gitlab_mr_viewer.as_mut() {
                        viewer.loading = false;
                        viewer.error = Some(LOST.into());
                    }
                }
            }
        }
        if let Some(viewer) = self.gitlab_mr_viewer.as_mut() {
            if let Some(rx) = viewer.changes_rx.as_ref() {
                let result = match rx.try_recv() {
                    Ok(result) => Some(result),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Some(Err("Could not load the changes".into()))
                    }
                };
                if let Some(result) = result {
                    viewer.changes_rx = None;
                    gitlab_changed = true;
                    match result {
                        Ok(changes) => viewer.show_changes(changes),
                        Err(error) => viewer.changes_error = Some(error),
                    }
                }
            }
            match viewer.ai_rx.as_ref().map(|rx| rx.try_recv()) {
                Some(Ok((detail, changes))) => {
                    viewer.ai_rx = None;
                    gitlab_changed = true;
                    viewer.show_detail(detail);
                    viewer.show_changes(changes);
                }
                // The AI request says what went wrong.
                Some(Err(mpsc::TryRecvError::Disconnected)) => viewer.ai_rx = None,
                Some(Err(mpsc::TryRecvError::Empty)) | None => {}
            }
        }
        if let Some(rx) = self.gitlab_pipelines_bg_rx.as_ref() {
            match rx.try_recv() {
                Ok((root, res, open)) => {
                    self.gitlab_pipelines_bg_rx = None;
                    gitlab_changed = true;
                    if root == self.repo.root {
                        let mut failure = None;
                        match res {
                            Ok(pipelines) => {
                                let github = self.repo_host() == Some(GitHost::GitHub);
                                let by_sha = &mut self.gitlab_pipelines_by_sha;
                                // More can have changed than one answer holds. The older ones may
                                // then show a status that is long gone, so start again. GitHub
                                // always answers with its newest runs, whatever changed.
                                let known = by_sha.values().flatten().map(|pipeline| &pipeline.updated_at).max();
                                let oldest = pipelines.iter().map(|pipeline| &pipeline.updated_at).min();
                                if github || pipelines.cut && oldest > known {
                                    by_sha.clear();
                                }
                                for pipeline in pipelines.into_iter().chain(open) {
                                    if pipeline.sha.is_empty() {
                                        continue;
                                    }
                                    let entries = by_sha.entry(pipeline.sha.clone()).or_default();
                                    if let Some(existing) = entries.iter_mut().find(|p| p.id == pipeline.id) {
                                        *existing = pipeline;
                                    } else {
                                        entries.push(pipeline);
                                    }
                                    entries.sort_by_key(|pipeline| std::cmp::Reverse(pipeline.id));
                                }
                                let mut refresh_open_jobs = false;
                                if let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() {
                                    if let Some(updated) = by_sha
                                        .get(&viewer.pipeline.sha)
                                        .and_then(|pipelines| {
                                            pipelines.iter().find(|p| p.id == viewer.pipeline.id)
                                        })
                                    {
                                        let status_changed = viewer.pipeline.status != updated.status;
                                        if status_changed
                                            || !gitlab::ci_status_is_finished(&updated.status)
                                        {
                                            viewer.final_jobs_loaded = false;
                                        }
                                        viewer.pipeline = updated.clone();
                                        if status_changed {
                                            refresh_open_jobs = true;
                                        }
                                    }
                                }
                                if refresh_open_jobs {
                                    self.fetch_open_gitlab_pipeline_jobs();
                                }
                            }
                            Err(err) => failure = Some(err),
                        }
                        self.finish_refresh_part(failure, |part| part.pipelines_done = true);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_pipelines_bg_rx = None;
                    gitlab_changed = true;
                    self.finish_refresh_part(Some(LOST.into()), |part| part.pipelines_done = true);
                }
            }
        }
        if let Some(rx) = self.gitlab_pipeline_jobs_rx.as_ref() {
            match rx.try_recv() {
                Ok((project, pipeline_id, pipeline_was_finished, res)) => {
                    self.gitlab_pipeline_jobs_rx = None;
                    gitlab_changed = true;
                    let mut reload_log = false;
                    let live_logs = project.0 == GitHost::GitLab && self.gitlab_job_log_rx.is_none();
                    if self.repo_project() == Some(project) {
                        if let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() {
                            if viewer.pipeline.id == pipeline_id {
                                viewer.loading_jobs = false;
                                match res {
                                    Ok(mut jobs) => {
                                        for job in &mut jobs {
                                            if let Some(previous) = viewer.jobs.iter().find(|previous| {
                                                previous.id == job.id
                                                    && gitlab::job_has_run(&previous.status)
                                            }) {
                                                job.status.clone_from(&previous.status);
                                            }
                                        }
                                        viewer.final_jobs_loaded = pipeline_was_finished;
                                        if let Some(selected) = viewer.selected_job.as_mut() {
                                            if let Some(updated) =
                                                jobs.iter().find(|job| job.id == selected.id)
                                            {
                                                // The log of a running job grows. GitHub has one only
                                                // once the job has finished.
                                                let ended = gitlab::job_has_run(&updated.status)
                                                    && !gitlab::job_has_run(&selected.status);
                                                reload_log = ended || live_logs && updated.status == "running";
                                                *selected = updated.clone();
                                            }
                                        }
                                        viewer.jobs = jobs;
                                        viewer.jobs_error = None;
                                    }
                                    Err(err) => {
                                        viewer.jobs_error = Some(err);
                                    }
                                }
                            }
                        }
                    }
                    if reload_log {
                        self.load_gitlab_job_log();
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_pipeline_jobs_rx = None;
                    gitlab_changed = true;
                    if let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() {
                        viewer.loading_jobs = false;
                        viewer.jobs_error = Some(LOST.into());
                    }
                }
            }
        }
        if let Some(rx) = self.gitlab_job_log_rx.as_ref() {
            match rx.try_recv() {
                Ok((project, job_id, res)) => {
                    self.gitlab_job_log_rx = None;
                    gitlab_changed = true;
                    if self.repo_project() == Some(project) {
                        if let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() {
                            if viewer.selected_job.as_ref().map(|j| j.id) == Some(job_id) {
                                viewer.loading_log = false;
                                match res {
                                    Ok(log) => {
                                        viewer.log_lines = Some(log.lines().map(str::to_owned).collect());
                                        viewer.log_error = None;
                                    }
                                    Err(err) => {
                                        // A running job is asked for again soon.
                                        let runs = viewer.selected_job.as_ref().is_some_and(|job| job.status == "running");
                                        if viewer.log_lines.is_none() || !runs {
                                            viewer.log_error = Some(err);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_job_log_rx = None;
                    gitlab_changed = true;
                    if let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() {
                        viewer.loading_log = false;
                        viewer.log_error = Some(LOST.into());
                    }
                }
            }
        }
        if let Some(rx) = self.gitlab_issues_bg_rx.as_ref() {
            match rx.try_recv() {
                Ok((root, state, res)) => {
                    self.gitlab_issues_bg_rx = None;
                    self.gitlab_issues_loading = false;
                    gitlab_changed = true;
                    let expected_state = if self.gitlab_issues_filter == "Closed" {
                        "closed"
                    } else {
                        "opened"
                    };
                    if root == self.repo.root && state == expected_state {
                        match res {
                            Ok(issues) => {
                                self.gitlab_issues = issues;
                                self.gitlab_issues_error = None;
                            }
                            Err(err) => self.gitlab_issues_error = Some(err),
                        }
                        self.finish_refresh_part(self.gitlab_issues_error.clone(), |part| part.issues_done = true);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_issues_bg_rx = None;
                    self.gitlab_issues_loading = false;
                    self.gitlab_issues_error = Some(LOST.into());
                    gitlab_changed = true;
                    self.finish_refresh_part(Some(LOST.into()), |part| part.issues_done = true);
                }
            }
        }
        if let Some(rx) = self.gitlab_issue_detail_rx.as_ref() {
            match rx.try_recv() {
                Ok(((host, project), iid, res)) => {
                    self.gitlab_issue_detail_rx = None;
                    gitlab_changed = true;
                    if let Some(viewer) = self.gitlab_issue_viewer.as_mut() {
                        if viewer.issue.host == host && viewer.project == project && viewer.issue.iid == iid {
                            viewer.loading = false;
                            match res {
                                Ok(detail) => {
                                    viewer.issue = detail.issue.clone();
                                    viewer.detail = Some(detail);
                                    viewer.error = None;
                                }
                                Err(err) => {
                                    viewer.error = Some(err);
                                }
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_issue_detail_rx = None;
                    gitlab_changed = true;
                    if let Some(viewer) = self.gitlab_issue_viewer.as_mut() {
                        viewer.loading = false;
                        viewer.error = Some(LOST.into());
                    }
                }
            }
        }
        for host in GitHost::ALL {
            let answer = self.account(host).user_rx.as_ref().map(mpsc::Receiver::try_recv);
            if !matches!(answer, None | Some(Err(mpsc::TryRecvError::Empty))) {
                self.account_mut(host).user_rx = None;
            }
            // Without a name the "Assigned" filters stay empty. The next refresh asks again.
            if let Some(Ok((server_url, Ok(user)))) = answer {
                let config = self.session.preferences.host_mut(host);
                let same = host.normalize_server_url(&config.server_url).is_ok_and(|url| url == server_url);
                if same && config.connected_username.is_none() && !user.username.is_empty() {
                    config.connected_username = Some(user.username);
                    config.connected_name = Some(user.name).filter(|name| !name.trim().is_empty());
                    gitlab_changed = true;
                    self.save();
                }
            }
            let account = self.account_mut(host);
            let Some(rx) = account.browse_rx.as_ref() else {
                continue;
            };
            match rx.try_recv() {
                Ok(res) => {
                    account.browse_rx = None;
                    account.browse_loading = false;
                    account.browse_loaded = true;
                    gitlab_changed = true;
                    match res {
                        Ok(projects) => {
                            account.browse_projects = projects;
                            account.browse_error = None;
                        }
                        Err(err) => account.browse_error = Some(err),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    account.browse_rx = None;
                    account.browse_loading = false;
                }
            }
        }
        if let Some(rx) = self.launchpad_rx.as_ref() {
            match rx.try_recv() {
                Ok((data, error)) => {
                    self.launchpad_rx = None;
                    self.launchpad_loading = false;
                    gitlab_changed = true;
                    self.launchpad_error = error;
                    if let Some(data) = data {
                        let mut renamed = false;
                        for (host, username) in &data.usernames {
                            let config = self.session.preferences.host_mut(*host);
                            if !username.is_empty() && config.connected_username.as_deref() != Some(username) {
                                config.connected_username = Some(username.clone());
                                config.connected_name = None;
                                renamed = true;
                            }
                        }
                        if renamed {
                            self.save();
                        }
                        self.launchpad_data = Some(data);
                        self.launchpad_last_updated = Some(format_local_hm());
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.launchpad_rx = None;
                    self.launchpad_loading = false;
                }
            }
        }
        if let Some(rx) = self.launchpad_mr_discussions_rx.as_ref() {
            match rx.try_recv() {
                Ok((key, res)) => {
                    self.launchpad_mr_discussions_rx = None;
                    if self.launchpad_mr_discussions_loading.as_deref() == Some(key.as_str()) {
                        self.launchpad_mr_discussions_loading = None;
                    }
                    gitlab_changed = true;
                    match res {
                        Ok(discussions) => {
                            self.launchpad_mr_discussions.insert(key, discussions);
                            self.launchpad_mr_discussions_error = None;
                        }
                        Err(err) => {
                            self.launchpad_mr_discussions_error = Some((key, err));
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.launchpad_mr_discussions_rx = None;
                    self.launchpad_mr_discussions_loading = None;
                }
            }
        }
        if let Some(rx) = self.launchpad_clone_url_rx.as_ref() {
            match rx.try_recv() {
                Ok((expected_fallback, Ok(url))) => {
                    self.launchpad_clone_url_rx = None;
                    if !url.is_empty() {
                        if let Some(d) = self.dialog.as_mut() {
                            if d.kind == "Clone repository" && d.value == expected_fallback {
                                d.value = url;
                                if self.editing == Some(Field::Value) {
                                    self.cursor = d.value.len();
                                    self.selection_anchor = d.value.len();
                                }
                                gitlab_changed = true;
                            }
                        }
                    }
                }
                Ok((_, Err(_))) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.launchpad_clone_url_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.real() && self.repo.root != self.gitlab_repo_checked_root {
            self.detect_gitlab_project(false);
            gitlab_changed = true;
        }
        let changed = self.poll_external_diffs() | self.poll_fetch() || changed || gitlab_changed;
        if self.poll_split() {
            return true;
        }
        let result = self
            .task
            .as_ref()
            .filter(|task| task.split.is_none())
            .map(|task| task.rx.try_recv())
            .and_then(|result| match result {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Git operation stopped unexpectedly".into()))
                }
            });
        if let Some(r) = result {
            let Task {
                label,
                command,
                history_only,
                undo_before,
                undo_direction,
                saved,
                retry_ctx,
                toast,
                request,
                aside,
                ..
            } = self.task.take().unwrap();
            self.toasts.retain(|shown| Some(shown.id) != toast);
            let aside = aside.and_then(|aside| aside.try_recv().ok());
            let reload_failed = matches!(&r, Ok((_, Err(_))));
            let r = apply_history_result(
                r,
                undo_direction,
                &mut self.undo_stack,
                &mut self.redo_stack,
            );
            let r = r.map_err(|error| {
                if reload_failed && label == "Opening repository" {
                    format!("Could not open the repository: {error}")
                } else if reload_failed {
                    format!("{label} succeeded, but repository refresh failed: {error}")
                } else {
                    error
                }
            });
            let is_commit = label == "Commit";
            if is_commit && (reload_failed || r.is_ok()) {
                if self.draft_before_amend.is_some() {
                    self.cancel_amend();
                } else {
                    // Hooks can take a while. What was typed in the meantime is for the next commit.
                    let (summary, description) = self.committing.take().unwrap_or_default();
                    for (text, committed) in [(&mut self.summary, summary), (&mut self.description, description)] {
                        if *text == committed {
                            text.clear();
                        }
                    }
                }
                self.save_draft();
            }
            let should_push_now = is_commit && std::mem::take(&mut self.push_after_commit);
            let log_detail = match &r {
                Ok((out, _)) => out.trim().lines().next().unwrap_or("Done").to_string(),
                Err(_) if is_commit => "Commit failed".into(),
                Err(err) => err.lines().next().unwrap_or("Failed").to_string(),
            };
            let cmd_copy = command.clone();
            if cmd_copy.starts_with("git push ")
                && (reload_failed || r.is_ok())
                && self.any_host_enabled()
                && self.repo.root == self.gitlab_repo_checked_root
                && matches!(self.gitlab_repo_state, gitlab::GitLabRepoState::Connected { .. })
            {
                // The service may create the pipeline asynchronously after accepting the push.
                let now = std::time::Instant::now();
                self.gitlab_push_pipeline_checks = [20, 8, 0]
                    .map(|secs| now + Duration::from_secs(secs))
                    .to_vec();
            }
            self.activity_log.push(ActivityEntry {
                label: label.clone(),
                command,
                detail: log_detail,
                is_error: r.is_err(),
            });
            if self.activity_log.len() > 200 {
                self.activity_log.remove(0);
            }
            if history_only {
                match r {
                    Ok((_, Some(repo))) => {
                        self.replace_repo_preserving_selection(repo);
                        // Only the commit list grew. Keep the known state and check
                        // again, since a check in progress was dropped.
                        self.bg_sync_rx = None;
                        self.sync_retry_at = Some(std::time::Instant::now());
                        self.notice = format!("Showing {} commits", self.repo.commits.len());
                    }
                    Err(error) => {
                        self.notice = error;
                        self.error = true;
                    }
                    Ok((_, None)) => {}
                }
                return true;
            }
            match r {
                Ok((out, repo)) => {
                    self.notice = if out.trim().is_empty() {
                        format!("{label} · Done")
                    } else {
                        out.trim().into()
                    };
                    self.error = false;
                    if let Some(repo) = repo {
                        if self.repo.root != repo.root {
                            // A draft may have been started while this task was running.
                            if self.guard_draft() {
                                self.session.active = self.repo.root.clone();
                                return true;
                            }
                            self.park_repo();
                            self.unpark_repo(&repo.root);
                            self.toolbar_prompt = None;
                            self.pending_intent_after_add_remote = None;
                            self.file_editor = None;
                            self.solo_branch = None;
                self.pinned_branch = None;
                            self.hidden_branches.clear();
                            self.compare_commit = None;
                            if self.merge.as_ref().is_some_and(|m| !m.is_preview()) {
                                self.merge = None;
                            }
                            self.file_history_state = None;
                            self.blame_lines = None;
                            self.file_contents = None;
                            self.binary_file = None;
                            self.file_inspection = None;
                            self.commit_files.clear();
                            self.all_commit_files = None;
                            self.show_all_commit_files = false;
                            self.commit_file_statuses.clear();
                            self.commit_file_stats.clear();
                            self.ai_compose = None;
                            self.graph_cache = None;
                            if matches!(
                                self.editing,
                                Some(
                                    Field::FileEditor
                                        | Field::EditorFind
                                        | Field::EditorReplace
                                        | Field::Merge
                                        | Field::DiffSearch
                                        | Field::CommitSearch
                                        | Field::Summary
                                        | Field::Description
                                        | Field::StashMessage
                                )
                            ) {
                                self.editing = None;
                            }
                        } else if undo_direction == 0
                            && label != "Rename branch"
                            && repo.pending_operation.is_none()
                        {
                            if let Some((prev_head, prev_branch)) = undo_before {
                                if let Some(after_head) = git::head_sha(&repo.root) {
                                    let saved = saved.and_then(|saved| saved.try_recv().ok())
                                        .filter(|(before, after)| before != after || after_head != prev_head);
                                    if after_head != prev_head || repo.branch != prev_branch || saved.is_some() {
                                        self.undo_stack.push(UndoEntry {
                                            label: match saved {
                                                Some((git::Saved::Index { .. }, _)) => "AI commit split".into(),
                                                _ => label.clone(),
                                            },
                                            prev_head,
                                            prev_branch,
                                            after_head,
                                            after_branch: repo.branch.clone(),
                                            saved,
                                        });
                                        if self.undo_stack.len() > 30 {
                                            self.undo_stack.remove(0);
                                        }
                                        self.redo_stack.clear();
                                    }
                                }
                            }
                        }
                        let prev_files = std::mem::take(&mut self.repo.files);
                        let was_wip_diff = !self.file.is_empty()
                            && self.selected.is_none()
                            && self.selected_stash.is_none()
                            && self.file_history_state.is_none();
                        let remotes_unchanged = self.repo.root == repo.root
                            && self.repo.remotes == repo.remotes;
                        let same_repo_refresh = label == "Refresh" && self.repo.root == repo.root;
                        if same_repo_refresh {
                            self.replace_repo_preserving_selection(repo);
                        } else {
                            self.repo = repo;
                            self.refresh_branch_filters();
                        }
                        self.graph_cache = None;
                        if label == "Refresh" && self.any_host_enabled() {
                            if remotes_unchanged
                                && self.repo.root == self.gitlab_repo_checked_root
                                && matches!(self.gitlab_repo_state, gitlab::GitLabRepoState::Connected { .. })
                            {
                                self.start_gitlab_refresh_toast("Checking the connected project…");
                                self.fetch_gitlab_merge_requests();
                                self.fetch_gitlab_pipelines();
                                self.fetch_gitlab_issues();
                                self.fetch_open_gitlab_pipeline_jobs();
                            } else {
                                self.detect_gitlab_project(true);
                            }
                        }
                        self.reset_sync_baseline();
                        if matches!(
                            label.as_str(),
                            "Opening repository" | "Clone repository" | "Initialize repository"
                        ) {
                            if (label != "Opening repository" || self.tab != "Launchpad")
                                && (!self.detached_window || self.active_doc_tab().is_none())
                            {
                                self.tab = "Graph".into();
                            }
                            self.settings = false;
                            if std::mem::take(&mut self.sample_mr_pending) {
                                self.show_sample_mr_tab();
                            }
                        }
                        if matches!(label.as_str(), "Pop stash" | "Apply stash" | "Drop stash") {
                            self.selected_stash = None;
                        }
                        let editor_matches_file = self
                            .file_editor
                            .as_ref()
                            .is_some_and(|e| e.path == self.file);
                        let file_still_in_group = self.repo.files.iter().any(|f| {
                            f.path == self.file
                                && if self.staged_diff {
                                    f.is_staged()
                                } else {
                                    f.is_unstaged()
                                }
                        });
                        if !same_repo_refresh {
                            self.selected = None;
                            self.selected_stash = None;
                        }
                        match refresh_diff_action(
                            &label,
                            same_repo_refresh,
                            was_wip_diff,
                            editor_matches_file,
                            file_still_in_group,
                        ) {
                            RefreshDiffAction::ReloadCurrent => {
                                self.reload_current_diff();
                            }
                            RefreshDiffAction::AdvanceNext => {
                                if let Some(next_path) = next_diff_file_in_group(
                                    &prev_files,
                                    &self.repo.files,
                                    &self.file,
                                    self.staged_diff,
                                    &self.file_filter,
                                    self.reverse_file_order,
                                ) {
                                    let staged = self.staged_diff;
                                    self.select_file(next_path, staged);
                                } else {
                                    self.file.clear();
                                    self.diff.clear();
                                    self.comparison_data = None;
                                }
                            }
                            RefreshDiffAction::Clear => {
                                self.file.clear();
                                self.file_history_state = None;
                                self.diff.clear();
                                self.comparison_data = None;
                            }
                        }
                        if !self.session.paths.contains(&self.repo.root) {
                            self.session.paths.push(self.repo.root.clone())
                        }
                        if !self.session.open_tabs.contains(&self.repo.root) {
                            self.session.open_tabs.push(self.repo.root.clone())
                        }
                        self.session.active = self.repo.root.clone();
                        self.save();
                        self.record_action_toast(&label, &cmd_copy, &out);
                        match label.as_str() {
                            "Add worktree" => self.worktree_added(),
                            "Remove worktree" => self.worktree_removed(),
                            _ => {}
                        }
                        if should_push_now && self.fetch.is_some() {
                            self.push_after_fetch = Some((self.repo.root.clone(), self.repo.branch.clone()));
                            self.push_toast(ToastVariant::Info, "Push is next", "It starts when the fetch is over.", 5_000);
                        } else if should_push_now {
                            self.push_current_branch();
                        } else if label == "Add remote"
                            && self.pending_intent_after_add_remote.is_some()
                        {
                            if let Some((branch, intent)) =
                                self.pending_intent_after_add_remote.take()
                            {
                                self.open_set_upstream_prompt(&branch, intent);
                            }
                        } else if self.session.preferences.auto_update_submodules
                            && !self.repo.submodules.is_empty()
                            && matches!(
                                label.as_str(),
                                "Pull"
                                    | "Pull (ff-only)"
                                    | "Pull (rebase)"
                                    | "Checkout"
                                    | "Checkout branch"
                                    | "Checkout remote"
                                    | "Checkout remote branch"
                                    | "Checkout commit"
                                    | "Checkout tag"
                                    | "Merge"
                                    | "Merge branch"
                                    | "Fast-forward"
                                    | "Rebase"
                                    | "Rebase branch"
                                    | "Interactive rebase"
                            )
                        {
                            self.action(
                                "Update submodules",
                                &["submodule", "update", "--init", "--recursive"],
                            );
                        }
                    } else {
                        self.record_action_toast(&label, &cmd_copy, &out);
                    }
                }
                Err(e) if e == git::CANCELLED => {
                    self.say_cancelled(&label, retry_ctx.as_ref().map_or(&[][..], |context| &context.args));
                    if self.real() {
                        self.bg_sync_rx = None;
                        self.sync_retry_at = Some(std::time::Instant::now());
                    }
                }
                Err(e) => {
                    let offered = self.offer_to_set_changes_aside(request, &e);
                    if label == "Refresh" {
                        self.manual_refresh_toast = false;
                    }
                    let err_title = if reload_failed {
                        "Repository Refresh Failed".to_string()
                    } else if label.starts_with("Push") || label == "Force push (with lease)" {
                        "Push Failed".to_string()
                    } else if label.starts_with("Pull") {
                        "Pull Failed".to_string()
                    } else if label.starts_with("Fetch") {
                        "Fetch Failed".to_string()
                    } else if label.starts_with("Merge") {
                        "Merge Failed".to_string()
                    } else {
                        format!("{label} Failed")
                    };
                    let err_summary: String = if is_commit && !reload_failed {
                        self.commit_failure_output.clone_from(&e);
                        self.dialog("Commit Failed", &e);
                        self.editing = None;
                        "See commit output for details.".into()
                    } else {
                        e.trim()
                            .lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty())
                            .take(2)
                            .collect::<Vec<_>>()
                            .join(" ")
                    };
                    if !offered {
                        self.show_toast(
                            ToastVariant::Error,
                            err_title,
                            if err_summary.is_empty() {
                                e.clone()
                            } else {
                                err_summary
                            },
                            8_000,
                        );
                    }
                    if label == "Opening repository" {
                        self.session.active = self.repo.root.clone();
                        if !self.real() && self.in_repo_view() {
                            self.show_repository_management();
                        }
                    } else if matches!(label.as_str(), "Pop stash" | "Apply stash") {
                        self.dialog("Details", &e);
                    } else if !reload_failed
                        && matches!(
                            label.as_str(),
                            "Push" | "Set upstream & push" | "Force push (with lease)"
                        )
                        && !git::needs_http_auth(&e)
                        && is_non_fast_forward_push_error(&e)
                    {
                        let (remote, branch, remote_branch) =
                            match extract_push_target_from_command(&cmd_copy) {
                                Some((r, b, rb)) => (r, b, rb),
                                None => (None, self.repo.branch.trim().to_string(), None),
                            };
                        if !branch.is_empty() && branch != "HEAD" && branch != "Detached HEAD" {
                            let stale_lease = label == "Force push (with lease)"
                                || e.to_ascii_lowercase().contains("stale info");
                            self.toolbar_prompt = Some(ToolbarPrompt::PushRejected {
                                branch,
                                remote,
                                remote_branch,
                                stale_lease,
                            });
                        }
                    }
                    if !reload_failed && !is_commit && git::needs_http_auth(&e) {
                        if let Some(mut ctx) = retry_ctx {
                            if let Some(url) = git::extract_auth_url(&e) {
                                ctx.url_hint = url;
                            }
                            self.ask_for_credentials(ctx);
                        }
                    }
                    self.notice = if is_commit && !reload_failed { "Commit failed".into() } else { e };
                    self.error = true;
                    // A failed merge may still have created conflicts in the worktree.
                    if self.real() && git::is_own_git_repo_root(&self.repo.root) {
                        let limit = self.repo.commits.len().max(git::HISTORY_PAGE_SIZE);
                        if let Ok(repo) = git::load_with_fingerprint(&self.repo.root, limit) {
                            if self.repo.root != repo.root {
                                self.cancel_amend();
                            }
                            let operation_started = self.repo.pending_operation.is_none()
                                && repo.pending_operation.is_some();
                            let conflicts_started = !self.repo.has_conflicts() && repo.has_conflicts();
                            self.repo = repo;
                            self.graph_cache = None;
                            self.reset_sync_baseline();
                            self.refresh_branch_filters();
                            if operation_started || conflicts_started || self.selected.is_some() {
                                self.working_tree();
                            }
                        }
                    }
                    match label.as_str() {
                        "Add worktree" => {
                            let error = self.notice.clone();
                            self.worktree_failed(&error);
                        }
                        "Remove worktree" => self.removing_worktree = None,
                        _ => {}
                    }
                }
            }
            if let Some(aside) = aside {
                self.changes_were_set_aside(aside);
            }
            true
        } else {
            changed
        }
    }
}

pub(crate) fn extract_push_target_from_command(
    command: &str,
) -> Option<(Option<String>, String, Option<String>)> {
    let tokens: Vec<&str> = command.split_whitespace().collect();
    let idx = tokens
        .iter()
        .rposition(|token| token.starts_with("refs/heads/"))?;
    let rest = tokens[idx].strip_prefix("refs/heads/")?;
    let (local, remote_branch) = match rest.split_once(':') {
        Some((l, r)) => {
            let rb = r.strip_prefix("refs/heads/").unwrap_or(r).trim();
            (l.trim(), (!rb.is_empty()).then(|| rb.to_string()))
        }
        None => (rest.trim(), None),
    };
    if local.is_empty() {
        return None;
    }
    let remote = idx
        .checked_sub(1)
        .map(|i| tokens[i])
        .filter(|t| !t.is_empty() && !t.starts_with('-'))
        .map(str::to_string);
    Some((remote, local.to_string(), remote_branch))
}

#[cfg(test)]
mod poll_tests {
    use super::extract_push_target_from_command;

    #[test]
    fn extracts_pushed_branch_and_remote_from_refspec_for_non_current_branch() {
        assert_eq!(
            extract_push_target_from_command(
                "git push --set-upstream -- origin refs/heads/feature/ui:refs/heads/feature/ui"
            ),
            Some((
                Some("origin".into()),
                "feature/ui".into(),
                Some("feature/ui".into())
            ))
        );
        assert_eq!(
            extract_push_target_from_command(
                "git push --force-with-lease --force-if-includes --set-upstream -- upstream refs/heads/fix-1:refs/heads/main"
            ),
            Some((
                Some("upstream".into()),
                "fix-1".into(),
                Some("main".into())
            ))
        );
        assert_eq!(extract_push_target_from_command("git push --tags -- origin"), None);
    }
}
