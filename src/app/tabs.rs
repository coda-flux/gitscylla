//! Workspace tab ordering, multi-window tab dragging, and document tab management on `App`.

use crate::*;
use ai_answers::AiAnswer;

impl App {
    pub(crate) fn ordered_tabs(&self) -> Vec<WorkspaceTab> {
        let mut tabs: Vec<_> = self
            .tab_order
            .iter()
            .filter(|tab| match tab {
                WorkspaceTab::Repo(path) => self.session.open_tabs.contains(path),
                WorkspaceTab::Document(doc) => self.doc_tab_is_open(*doc),
            })
            .cloned()
            .collect();
        for path in self.session.open_tabs.iter().filter(|path| !path.is_empty()) {
            let tab = WorkspaceTab::Repo(path.clone());
            if !tabs.contains(&tab) {
                let index = tabs
                    .iter()
                    .rposition(|tab| matches!(tab, WorkspaceTab::Repo(_)))
                    .map_or(0, |index| index + 1);
                tabs.insert(index, tab);
            }
        }
        for doc in DocTab::ALL {
            let tab = WorkspaceTab::Document(doc);
            if self.doc_tab_is_open(doc) && !tabs.contains(&tab) {
                tabs.push(tab);
            }
        }
        tabs
    }

    pub(crate) fn reorder_tabs(&mut self, source: &WorkspaceTab, slot: usize) {
        let mut tabs = self.ordered_tabs();
        let Some(from) = tabs.iter().position(|tab| tab == source) else {
            return;
        };
        let to = slot.min(tabs.len());
        let to = to - usize::from(from < to);
        if from == to {
            return;
        }
        let moved = tabs.remove(from);
        tabs.insert(to, moved);
        self.save_tab_order(tabs);
    }

    pub(crate) fn place_transferred_tab(&mut self, tab: WorkspaceTab, index: usize) {
        let mut tabs = self.ordered_tabs();
        tabs.retain(|existing| existing != &tab);
        tabs.insert(index.min(tabs.len()), tab);
        self.save_tab_order(tabs);
    }

    pub(crate) fn save_tab_order(&mut self, tabs: Vec<WorkspaceTab>) {
        self.session.open_tabs = tabs
            .iter()
            .filter_map(|tab| match tab {
                WorkspaceTab::Repo(path) => Some(path.clone()),
                WorkspaceTab::Document(_) => None,
            })
            .collect();
        self.tab_order = tabs;
        self.save();
    }

    pub(crate) fn incoming_tab_position(
        window: &gpui::Window,
        tab_bar_height: f32,
    ) -> Option<gpui::Point<gpui::Pixels>> {
        window.pointer_over_window().filter(|position| {
            position.x >= px(0.)
                && position.x < window.viewport_size().width
                && position.y >= px(0.)
                && position.y < px(tab_bar_height)
        })
    }

    pub(crate) fn drop_tab_outside_bar(
        &mut self,
        tab: WorkspaceTab,
        detach_if_missed: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let target = cx.windows().into_iter().find_map(|handle| {
            if handle == window.window_handle() {
                return None;
            }
            let handle = handle.downcast::<App>()?;
            let index = handle.update(cx, |app, window, _| {
                let position = Self::incoming_tab_position(
                    window,
                    app.session.preferences.ui_metrics.tab_bar_h,
                )?;
                Some(
                    app.tab_midpoints
                        .borrow()
                        .iter()
                        .filter(|(existing, midpoint)| existing != &tab && *midpoint <= position.x)
                        .count(),
                )
            }).ok()??;
            Some((handle, index))
        });
        if target.is_some() || detach_if_missed {
            self.move_tab_to_window(tab, window, cx, target);
        }
    }

    pub(crate) fn move_tab_to_window(
        &mut self,
        tab: WorkspaceTab,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
        target: Option<(gpui::WindowHandle<App>, usize)>,
    ) {
        let path = match &tab {
            WorkspaceTab::Repo(path) if self.session.open_tabs.contains(path) => {
                if self.task.is_some() {
                    self.show_toast(
                        ToastVariant::Info,
                        "Repository is busy",
                        "Wait for the current operation to finish before moving its tab.",
                        3500,
                    );
                    cx.notify();
                    return;
                }
                if !git::is_own_git_repo_root(path) {
                    self.notice = "The repository is no longer available.".into();
                    self.error = true;
                    cx.notify();
                    return;
                }
                path.clone()
            }
            WorkspaceTab::Document(doc) if self.doc_tab_is_open(*doc) => self.repo.root.clone(),
            _ => return,
        };
        self.save_draft();
        let handle = if let Some((target, index)) = target {
            let accepted = target.update(cx, |app, target_window, cx| {
                match &tab {
                    WorkspaceTab::Repo(path) => {
                        if app.task.is_some() && app.repo.root != *path {
                            return false;
                        }
                        app.place_transferred_tab(tab.clone(), index);
                        app.settings = false;
                        if app.repo.root == *path {
                            app.tab = "Graph".into();
                        } else {
                            app.open(path.clone());
                        }
                    }
                    WorkspaceTab::Document(doc) => {
                        if app.doc_tab_is_open(*doc)
                            || (*doc != DocTab::AiResult && app.repo.root != path)
                        {
                            return false;
                        }
                    }
                }
                target_window.activate_window();
                cx.notify();
                true
            }).unwrap_or(false);
            if !accepted {
                self.show_toast(
                    ToastVariant::Info,
                    "Tab kept in this window",
                    "The destination is busy or cannot accept this tab.",
                    3500,
                );
                cx.notify();
                return;
            }
            target
        } else {
            let mut session = self.session.clone();
            session.active = path.clone();
            session.open_tabs = if path.is_empty() { Vec::new() } else { vec![path] };
            let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
            session.window_bounds = None;
            session.ai_answer = None;
            match open_workspace_window(
                cx,
                session,
                WindowBounds::Windowed(bounds),
                true,
                None,
                None,
                false,
            ) {
                Ok(handle) => handle,
                Err(error) => {
                    self.notice = format!("Could not move tab to a new window: {error}");
                    self.error = true;
                    cx.notify();
                    return;
                }
            }
        };
        match tab {
            WorkspaceTab::Repo(path) => {
                self.close_repo_tab(&path, window, cx);
                self.closed_tabs.retain(|closed| closed != &path);
                if self.session.active == path {
                    self.session.active = self.session.open_tabs.first().cloned().unwrap_or_default();
                    self.save();
                }
            }
            WorkspaceTab::Document(doc) => {
                let open = self.open_doc_tabs();
                let _ = handle.update(cx, |app, _, cx| {
                    // A window that already shows this repository has its own, maybe newer, data.
                    let known = app.gitlab_repo_checked_root == self.gitlab_repo_checked_root
                        && matches!(
                            app.gitlab_repo_state,
                            gitlab::GitLabRepoState::Connected { .. } | gitlab::GitLabRepoState::Detecting(_)
                        );
                    // Requests that still run here report to this window only. The other one
                    // then looks for the project itself.
                    let settled = matches!(self.gitlab_repo_state, gitlab::GitLabRepoState::Connected { .. })
                        && self.gitlab_repo_checked_root == self.repo.root
                        && self.gitlab_mrs_bg_rx.is_none()
                        && self.gitlab_pipelines_bg_rx.is_none()
                        && self.gitlab_issues_bg_rx.is_none();
                    // An AI answer can go to a window with another repository.
                    if settled && !known && doc != DocTab::AiResult {
                        app.gitlab_repo_state = self.gitlab_repo_state.clone();
                        app.gitlab_repo_checked_root = self.gitlab_repo_checked_root.clone();
                        app.gitlab_pipelines_by_sha = self.gitlab_pipelines_by_sha.clone();
                        app.gitlab_mrs = self.gitlab_mrs.clone();
                        app.gitlab_issues = self.gitlab_issues.clone();
                        app.gitlab_issues_filter = self.gitlab_issues_filter;
                    }
                    match doc {
                        DocTab::GitLabMr => {
                            app.gitlab_mr_viewer = self.gitlab_mr_viewer.take();
                            app.gitlab_mr_detail_rx = self.gitlab_mr_detail_rx.take();
                        }
                        DocTab::GitLabPipeline => {
                            app.gitlab_pipeline_viewer = self.gitlab_pipeline_viewer.take();
                            app.gitlab_pipeline_jobs_rx = self.gitlab_pipeline_jobs_rx.take();
                            app.gitlab_job_log_rx = self.gitlab_job_log_rx.take();
                        }
                        DocTab::GitLabIssue => {
                            app.gitlab_issue_viewer = self.gitlab_issue_viewer.take();
                            app.gitlab_issue_detail_rx = self.gitlab_issue_detail_rx.take();
                        }
                        DocTab::AiResult => app.show_ai_answer(self.take_ai_answer()),
                    }
                    if let Some((_, index)) = target {
                        app.place_transferred_tab(WorkspaceTab::Document(doc), index);
                    }
                    app.activate_doc_tab(doc);
                    cx.notify();
                });
                self.finish_closing_doc_tab(doc, open, window, cx);
            }
        }
        window.refresh();
        cx.notify();
    }

    pub(crate) fn open_doc_tabs(&self) -> Vec<DocTab> {
        self.ordered_tabs()
            .into_iter()
            .filter_map(|tab| match tab {
                WorkspaceTab::Document(doc) => Some(doc),
                WorkspaceTab::Repo(_) => None,
            })
            .collect()
    }

    /// The document tab currently shown in the main area, if any.
    pub(crate) fn active_doc_tab(&self) -> Option<DocTab> {
        if self.settings {
            return None;
        }
        DocTab::from_key(&self.tab).filter(|t| self.doc_tab_is_open(*t))
    }

    /// True while the repository graph view (not Launchpad, Repository Management,
    /// Preferences or a document tab) is showing.
    pub(crate) fn in_repo_view(&self) -> bool {
        self.tab != "Repository Management"
            && self.tab != "Launchpad"
            && DocTab::from_key(&self.tab)
                .filter(|t| self.doc_tab_is_open(*t))
                .is_none()
    }

    pub(crate) fn doc_tab_title(&self, tab: DocTab) -> String {
        match tab {
            DocTab::GitLabMr => self
                .gitlab_mr_viewer
                .as_ref()
                .map(|v| format!("{} {}", v.mr.number(), v.mr.title))
                .unwrap_or_default(),
            DocTab::GitLabPipeline => self
                .gitlab_pipeline_viewer
                .as_ref()
                .map(|v| v.pipeline.title())
                .unwrap_or_default(),
            DocTab::GitLabIssue => self
                .gitlab_issue_viewer
                .as_ref()
                .map(|v| format!("#{} {}", v.issue.iid, v.issue.title))
                .unwrap_or_default(),
            DocTab::AiResult => self
                .ai_result_tab
                .as_ref()
                .map(|r| r.title.clone())
                .unwrap_or_default(),
        }
    }

    pub(crate) fn close_doc_tab(&mut self, tab: DocTab, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let open = self.open_doc_tabs();
        match tab {
            DocTab::GitLabMr => {
                self.gitlab_mr_viewer = None;
                self.gitlab_mr_detail_rx = None;
            }
            DocTab::GitLabPipeline => {
                self.gitlab_pipeline_viewer = None;
                self.gitlab_pipeline_jobs_rx = None;
                self.gitlab_job_log_rx = None;
            }
            DocTab::GitLabIssue => {
                self.gitlab_issue_viewer = None;
                self.gitlab_issue_detail_rx = None;
            }
            DocTab::AiResult => drop(self.take_ai_answer()),
        }
        self.finish_closing_doc_tab(tab, open, window, cx);
    }

    pub(crate) fn finish_closing_doc_tab(
        &mut self,
        tab: DocTab,
        open: Vec<DocTab>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let pos = open.iter().position(|t| *t == tab);
        self.tab_order.retain(|entry| *entry != WorkspaceTab::Document(tab));
        if self.tab == tab.key() {
            let remaining: Vec<DocTab> = open.into_iter().filter(|t| *t != tab).collect();
            let next = pos.and_then(|p| {
                remaining
                    .get(p.min(remaining.len().saturating_sub(1)))
                    .copied()
            });
            self.tab = match next {
                Some(next) => next.key().into(),
                None if self.real() => "Graph".into(),
                None => "Repository Management".into(),
            };
        }
        if pos.is_some() {
            self.close_window_if_empty(window, cx);
        }
    }

    /// Fills the merge request tab with local sample data (used only by
    /// `--screenshot-sample-mr`, never contacts a server).
    pub(crate) fn show_sample_mr_tab(&mut self) {
        let Ok(mr) = serde_json::from_value::<gitlab::GitLabMergeRequest>(serde_json::json!({
            "iid": 42,
            "title": "Add offline mode to the sync service",
            "description": "## Summary\n\nLets the sync service queue changes while offline and replay them later.\n\n- Adds a local queue\n- Retries with backoff",
            "state": "opened",
            "source_branch": "feature/offline-sync",
            "target_branch": "main",
            "author": { "name": "Sample Author", "username": "sample" },
            "labels": ["feature", "sync"],
            "detailed_merge_status": "mergeable"
        })) else {
            return;
        };
        let sample_mr = mr.clone();
        let sonar_discussion = gitlab::GitLabDiscussion {
            id: "sonar-1".into(),
            individual_note: true,
            notes: vec![gitlab::GitLabDiscussionNote {
                id: 99,
                body: "<!-- sonar -->\r\n[![Quality Gate Passed](https://sonar.example.com/badge.png 'Quality Gate Passed')](https://sonar.example.com/dash)\r\n\r\n![](https://sonar.example.com/ok.png) [0 New issues](https://sonar.example.com/issues)\r\n\r\n| Metric | Value |\r\n| --- | --- |\r\n| Coverage | ![](https://sonar.example.com/cov.png) 94.2%<br/>on new code |\r\n".into(),
                author: gitlab::GitLabAuthor {
                    username: "sonarqube".into(),
                    name: "SonarQube Bot".into(),
                },
                created_at: "2026-12-01T09:05:00Z".into(),
                system: false,
                resolvable: false,
                resolved: None,
                position: Some(gitlab::GitLabDiscussionPosition {
                    old_path: Some("src/workspace/diff.rs".into()),
                    new_path: Some("src/workspace/diff.rs".into()),
                    old_line: None,
                    new_line: Some(150),
                }),
            }],
        };
        let mut discussions = gitlab::sample_mr_discussions(142);
        discussions.push(sonar_discussion);
        let sample_changes = vec![gitlab::GitLabMrChange {
            old_path: "src/workspace/diff.rs".into(),
            new_path: "src/workspace/diff.rs".into(),
            new_file: false,
            renamed_file: false,
            deleted_file: false,
            too_large: false,
            collapsed: false,
            diff: "@@ -145,6 +145,8 @@ fn stage_hunk(hunks: &[Hunk]) {\n     let mut out = Vec::new();\n-    for hunk in hunks {\n-        out.push(hunk.patch());\n+    if hunks.is_empty() {\n+        return;\n+    }\n+    for hunk in hunks {\n+        out.push(hunk.patch_cached());\n     }\n }\n".into(),
        }];
        self.gitlab_mr_viewer = Some(GitLabMrViewerState {
            project: git_host::ProjectRef { id: 101, path: "core/desktop-client".into() },
            mr: sample_mr.clone(),
            loading: false,
            detail: Some(gitlab::GitLabMrDetail {
                mr: sample_mr,
                notes: Vec::new(),
                notes_complete: true,
                discussions,
            }),
            error: None,
            active_tab: "Changes",
            changes: Some(std::rc::Rc::new(Listing::new(sample_changes, false))),
            shown_rows: HashMap::new(),
            change_list: Default::default(),
            changes_error: None,
            changes_rx: None,
            ai_rx: None,
            overview_list: Default::default(),
        });
        self.activate_doc_tab(DocTab::GitLabMr);
    }

    pub(crate) fn open_ai_result_tab(&mut self, title: &str, text: &str, warning: Option<String>) {
        let answer = AiAnswer {
            title: title.to_string(),
            text: text.to_string(),
            warning,
            repo: self.repo.root.clone(),
            at: ai_answers::now(),
            ..Default::default()
        };
        let answer = self.keep_ai_answer(answer);
        self.show_ai_answer(Some(answer));
        self.activate_doc_tab(DocTab::AiResult);
    }

    /// Saves an answer, or a longer version of one, and gives it its number.
    pub(crate) fn keep_ai_answer(&mut self, mut answer: AiAnswer) -> AiAnswer {
        if let Err(error) = ai_answers::replace(&mut answer) {
            let detail = format!("It will be gone when you quit GitScylla. {error}");
            self.push_toast(ToastVariant::Error, "Could not keep the AI answer", detail, 10000);
        }
        answer
    }

    /// Shows an answer in the AI tab, and remembers it for the next start.
    pub(crate) fn show_ai_answer(&mut self, answer: Option<AiAnswer>) {
        // An answer that could not be saved has no number.
        self.session.ai_answer = answer.as_ref().map(|answer| answer.id).filter(|id| *id != 0);
        self.ai_result_tab = answer;
        self.ai_past_answers = None;
        self.ai_result_scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.save();
    }

    fn take_ai_answer(&mut self) -> Option<AiAnswer> {
        let answer = self.ai_result_tab.take();
        self.show_ai_answer(None);
        answer
    }

    /// Lists the kept answers in the AI tab.
    pub(crate) fn open_past_ai_answers(&mut self) {
        let answers = match ai_answers::load() {
            Ok(answers) => answers,
            Err(error) => {
                self.notice = format!("Could not read the past AI answers: {error}");
                self.error = true;
                return;
            }
        };
        let Some(newest) = answers.first() else {
            self.notice = "There are no AI reviews, explanations or answers yet".into();
            self.error = false;
            return;
        };
        if self.ai_result_tab.is_none() {
            self.show_ai_answer(Some(newest.clone()));
        }
        self.ai_past_answers = Some(answers);
        self.activate_doc_tab(DocTab::AiResult);
    }

    pub(crate) fn delete_ai_answer(&mut self, id: u64, window: &mut gpui::Window, cx: &mut Context<Self>) {
        match ai_answers::remove(id) {
            Ok(()) => {
                self.notice = "Deleted the AI answer".into();
                self.error = false;
                let mut answers = self.ai_past_answers.take().unwrap_or_default();
                answers.retain(|answer| answer.id != id);
                if self.ai_result_tab.as_ref().is_some_and(|answer| answer.id == id) {
                    match answers.first() {
                        Some(newest) => self.show_ai_answer(Some(newest.clone())),
                        None => return self.close_doc_tab(DocTab::AiResult, window, cx),
                    }
                }
                self.ai_past_answers = Some(answers);
            }
            Err(error) => {
                self.notice = format!("Could not delete the AI answer: {error}");
                self.error = true;
            }
        }
    }

}
