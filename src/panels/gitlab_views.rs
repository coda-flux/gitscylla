//! Merge or pull request, pipeline or workflow run, and issue document tab views.

use super::*;

impl App {
    pub(crate) fn gitlab_mr_modal(&self, cx: &Context<Self>) -> Div {
        let Some(viewer) = self.gitlab_mr_viewer.as_ref() else {
            return column();
        };
        let mr = &viewer.mr;
        let host = mr.host;
        let web_url = mr.web_url.clone();
        let active_tab = viewer.active_tab;
        let all_discussions: Vec<gitlab::GitLabDiscussion> = viewer
            .detail
            .as_ref()
            .map(|d| d.discussions.clone())
            .filter(|list| !list.is_empty())
            .or_else(|| {
                self.launchpad_mr_discussions
                    .get(&mr.launchpad_key())
                    .cloned()
            })
            .unwrap_or_default();
        let general_discussions: Vec<gitlab::GitLabDiscussion> = all_discussions
            .iter()
            .filter(|d| d.position().is_none())
            .cloned()
            .collect();
        let inline_discussion_count = all_discussions
            .iter()
            .filter(|d| d.position().is_some())
            .count();
        // Fall back to flat `/notes` only when `/discussions` returned nothing (e.g. older GitLab).
        let fallback_notes: Vec<gitlab::GitLabMrNote> = if all_discussions.is_empty() {
            viewer
                .detail
                .as_ref()
                .map(|d| d.notes.iter().filter(|n| !n.system).cloned().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let overview_comment_count = if !all_discussions.is_empty() {
            general_discussions.len()
        } else {
            fallback_notes.len()
        };
        let changes_tab_label = match (viewer.changes.as_ref(), inline_discussion_count) {
            (Some(changes), 0) => format!("Changes ({})", changes.len()),
            (Some(changes), n) => format!("Changes ({} · {n} inline)", changes.len()),
            (None, 0) => "Changes".to_string(),
            (None, n) => format!("Changes ({n} inline)"),
        };
        let status_text = mr.status_label();
        let mr_pipeline = mr
            .sha
            .as_ref()
            // Launchpad opens requests of other projects, and these are the open repository's.
            .filter(|_| self.repo_project().is_some_and(|(open, project)| open == host && viewer.project.is_same(&project, host)))
            .and_then(|sha| self.gitlab_pipelines_by_sha.get(sha))
            .and_then(|list| gitlab::main_pipeline(list));
        let status_color = match status_text {
            "Ready to merge" => GREEN,
            "Draft" | "Checking…" | "Pipeline running" | "Checks running" | "Branch out of date" => 0xe0b25c,
            "Has conflicts" | "Cannot be merged" | "Blocked" | "Checks failed" | "Changes requested" => 0xe88b8b,
            "Closed" => MUTED,
            _ => TEAL,
        };

        column()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(PANEL))
            .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_modal_font))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .child(label(mr.number(), TEAL).text_size(crate::tpx(16.)))
                            .child(
                                label(mr.title.clone(), TEXT)
                                    .text_size(crate::tpx(16.))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(
                                label("READ-ONLY", 0xd8f5dc)
                                    .bg(rgb(0x284b3a))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .text_size(crate::tpx(10.))
                                    .flex_shrink_0(),
                            ),
                    )
                    .child(
                        row()
                            .gap_2()
                            .flex_shrink_0()
                            .child(outlined(
                                simple("mr-clone-repo", "Clone this repo", cx, move |app| {
                                    if let Some(v) = app.gitlab_mr_viewer.as_ref() {
                                        let mut target = v.mr.clone();
                                        if target.project_id == 0 {
                                            target.project_id = v.project.id;
                                        }
                                        app.clone_launchpad_mr_repo(&target);
                                    }
                                }),
                                false,
                            ))
                            .when(!web_url.is_empty(), |r| {
                                r.child(outlined(
                                    simple("mr-open-browser", "Open in Browser", cx, move |app| {
                                        match gitlab::open_web_url(&web_url) {
                                            Ok(()) => {
                                                app.notice = format!("Opened {} in browser", host.request());
                                                app.error = false;
                                            }
                                            Err(err) => {
                                                app.notice = err;
                                                app.error = true;
                                            }
                                        }
                                    }),
                                    false,
                                ))
                            })
                            .child(outlined(
                                button("mr-close", "Close Tab", cx, |app, window, cx| {
                                    app.close_doc_tab(crate::DocTab::GitLabMr, window, cx);
                                }),
                                false,
                            )),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        label(status_text, status_color)
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .bg(rgb(0x232934))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .text_size(crate::tpx(11.)),
                    )
                    .when_some(mr_pipeline, |r, pipe| {
                        let (sym, plabel, fg, bg) = pipe.status_display();
                        r.child(
                            simple(
                                "mr-open-pipeline",
                                match host {
                                    GitHost::GitLab => format!("{sym} Pipeline: {plabel}"),
                                    GitHost::GitHub => format!("{sym} {}: {plabel}", pipe.workflow),
                                },
                                cx,
                                move |app| {
                                    app.open_gitlab_pipeline(pipe.clone());
                                },
                            )
                            .debug_selector(|| "mr-open-pipeline".into())
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .bg(rgb(bg))
                            .text_color(rgb(fg))
                            .text_size(crate::tpx(11.)),
                        )
                    })
                    .child(
                        label(
                            format!("{} → {}", mr.source_branch, mr.target_branch),
                            TEXT,
                        )
                        .font_family(crate::code_font())
                        .text_size(crate::tpx(11.5)),
                    )
                    .child(
                        label(format!("by {}", mr.author.display_name()), MUTED)
                            .text_size(crate::tpx(11.5)),
                    )
                    .children(mr.labels.iter().take(6).map(|lbl| {
                        label(lbl.clone(), 0xd0e2ff)
                            .px_1p5()
                            .py(px(1.))
                            .rounded_sm()
                            .bg(rgb(0x2b3b52))
                            .text_size(crate::tpx(10.5))
                    })),
            )
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .pb_2()
                    .child(outlined(
                        simple(
                            "mr-tab-overview",
                            format!("Overview ({overview_comment_count})"),
                            cx,
                            |app| {
                                if let Some(v) = app.gitlab_mr_viewer.as_mut() {
                                    v.active_tab = "Overview";
                                }
                            },
                        )
                        .text_size(crate::tpx(12.)),
                        active_tab == "Overview",
                    ))
                    .child(outlined(
                        simple(
                            "mr-tab-changes",
                            changes_tab_label,
                            cx,
                            |app| app.show_gitlab_mr_changes(),
                        )
                        .text_size(crate::tpx(12.)),
                        active_tab == "Changes",
                    ))
                    .child(spacer())
                    .child(ai_button("mr-explain-ai", "✦ Explain", self.ai_busy, cx, App::explain_gitlab_mr_ai))
                    .child(ai_button("mr-review-ai", "✦ Review", self.ai_busy, cx, App::review_gitlab_mr_ai)),
            )
            .when(
                self.session.preferences.ai.enabled
                    && !self.session.preferences.ai.provider.is_agent(),
                |col| {
                    col.child(
                        label(
                            format!("AI tools send {} and {} details, comments, commit messages, and file changes to your configured AI service.", host.project(), host.request()),
                            MUTED,
                        )
                        .text_size(crate::tpx(10.5)),
                    )
                },
            )
            .when_some(viewer.error.as_ref(), |col, err| {
                col.child(label(err.clone(), 0xe88b8b).text_size(crate::tpx(12.)))
            })
            .when(viewer.detail.as_ref().is_some_and(|detail| !detail.notes_complete), |col| {
                col.child(comments_missing())
            })
            .when(active_tab == "Changes", |col| col.child(mr_changes(viewer, &all_discussions, cx)))
            .when(active_tab == "Overview", |col| col.child(
                column()
                    .id("mr-modal-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_3()
                    .pr_1()
                    .map(|body| {
                        let desc = mr
                            .description
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty());
                        body.child(
                            column()
                                .w_full()
                                .min_w_0()
                                .p_3()
                                .rounded_md()
                                .bg(rgb(0x1c1e24))
                                .border_1()
                                .border_color(rgb(BORDER))
                                .gap_2()
                                .child(label("Description", MUTED).text_size(crate::tpx(11.)))
                                .child(match desc {
                                    Some(md) => review::render_markdown(md).into_any_element(),
                                    None => label("No description provided.", MUTED)
                                        .text_size(crate::tpx(12.))
                                        .into_any_element(),
                                }),
                        )
                        .child(
                            column()
                                .gap_2()
                                .child(
                                    label(
                                        if viewer.loading {
                                            "General Comments (loading…)".to_string()
                                        } else {
                                            format!("General Comments ({overview_comment_count})")
                                        },
                                        MUTED,
                                    )
                                    .text_size(crate::tpx(11.5)),
                                )
                                .when(!viewer.loading && overview_comment_count == 0, |col| {
                                    col.child(
                                        label(
                                            if inline_discussion_count > 0 {
                                                format!(
                                                    "No general comments ({inline_discussion_count} inline discussion{} shown in Changes).",
                                                    if inline_discussion_count == 1 { "" } else { "s" }
                                                )
                                            } else {
                                                "No general comments yet.".into()
                                            },
                                            MUTED,
                                        )
                                        .text_size(crate::tpx(12.)),
                                    )
                                })
                                .children(general_discussions.into_iter().map(|disc| {
                                    super::render_discussion_thread_card(&disc, false, false)
                                }))
                                .children(fallback_notes.into_iter().map(|note| {
                                    let resolved_tag = match (note.resolvable, note.resolved) {
                                        (true, Some(true)) => Some(("Resolved", GREEN)),
                                        (true, Some(false)) => Some(("Unresolved", 0xe0b25c)),
                                        _ => None,
                                    };
                                    column()
                                        .w_full()
                                        .min_w_0()
                                        .p_2p5()
                                        .rounded_md()
                                        .bg(rgb(0x1c1e24))
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .gap_1p5()
                                        .child(
                                            row()
                                                .justify_between()
                                                .items_center()
                                                .child(
                                                    label(note.author.display_name(), TEXT)
                                                        .text_size(crate::tpx(11.5)),
                                                )
                                                .when_some(resolved_tag, |r, (tag, col)| {
                                                    r.child(
                                                        label(tag, col).text_size(crate::tpx(10.5)),
                                                    )
                                                }),
                                        )
                                        .child(review::render_markdown(&note.body))
                                })),
                        )
                    }),
            ))
    }

    pub(crate) fn gitlab_pipeline_modal(&self, cx: &Context<Self>) -> Div {
        let Some(viewer) = self.gitlab_pipeline_viewer.as_ref() else {
            return column();
        };
        let pipeline = &viewer.pipeline;
        let kind = pipeline.host.pipeline();
        let (sym, status_lbl, status_fg, status_bg) = pipeline.status_display();
        let web_url = pipeline.web_url.clone();
        let short_sha: String = pipeline.sha.chars().take(8).collect();

        // Group jobs by stage while preserving stage order.
        let mut stages: Vec<(String, Vec<gitlab::GitLabJob>)> = Vec::new();
        for job in &viewer.jobs {
            if let Some((_, list)) = stages.iter_mut().find(|(s, _)| s == &job.stage) {
                list.push(job.clone());
            } else {
                stages.push((job.stage.clone(), vec![job.clone()]));
            }
        }
        let selected_job_id = viewer.selected_job.as_ref().map(|j| j.id);
        let selected_job_url = viewer
            .selected_job
            .as_ref()
            .map(|j| j.web_url.clone())
            .unwrap_or_default();

        column()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(PANEL))
            .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_modal_font))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .child(
                                label(pipeline.title(), TEXT)
                                    .text_size(crate::tpx(16.)),
                            )
                            .child(
                                label(format!("{sym} {status_lbl}"), status_fg)
                                    .bg(rgb(status_bg))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .text_size(crate::tpx(11.)),
                            )
                            .child(
                                label("READ-ONLY", 0xd8f5dc)
                                    .bg(rgb(0x284b3a))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .text_size(crate::tpx(10.)),
                            ),
                    )
                    .child(
                        row()
                            .gap_2()
                            .when(!web_url.is_empty(), |r| {
                                r.child(outlined(
                                    simple(
                                        "pipe-open-browser",
                                        "Open in Browser",
                                        cx,
                                        move |app| {
                                            match gitlab::open_web_url(&web_url) {
                                                Ok(()) => {
                                                    app.notice = format!("Opened {kind} in browser");
                                                    app.error = false;
                                                }
                                                Err(err) => {
                                                    app.notice = err;
                                                    app.error = true;
                                                }
                                            }
                                        },
                                    ),
                                    false,
                                ))
                            })
                            .child(outlined(
                                button("pipe-close", "Close Tab", cx, |app, window, cx| {
                                    app.close_doc_tab(crate::DocTab::GitLabPipeline, window, cx);
                                }),
                                false,
                            )),
                    ),
            )
            .child(
                row()
                    .gap_3()
                    .items_center()
                    .child(
                        label(format!("Ref: {}", pipeline.ref_name), TEAL)
                            .font_family(crate::code_font())
                            .text_size(crate::tpx(11.5)),
                    )
                    .when(!short_sha.is_empty(), |r| {
                        r.child(
                            label(format!("Commit: {short_sha}"), MUTED)
                                .font_family(crate::code_font())
                                .text_size(crate::tpx(11.5)),
                        )
                    })
                    .child(
                        label(format!("{} jobs", viewer.jobs.len()), MUTED).text_size(crate::tpx(11.5)),
                    ),
            )
            .when_some(viewer.jobs_error.as_ref(), |col, err| {
                col.child(label(err.clone(), 0xe88b8b).text_size(crate::tpx(12.)))
            })
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(
                        column()
                            .id("pipe-stages-pane")
                            .w(px(290.))
                            .h_full()
                            .flex_shrink_0()
                            .overflow_y_scroll()
                            .p_2()
                            .gap_2()
                            .rounded_md()
                            .bg(rgb(0x1c1e24))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .when(viewer.loading_jobs, |col| {
                                col.child(label("Loading jobs…", MUTED).text_size(crate::tpx(12.)))
                            })
                            .when(!viewer.loading_jobs && stages.is_empty(), |col| {
                                col.child(
                                    label(format!("No jobs found for this {kind}."), MUTED)
                                        .text_size(crate::tpx(12.)),
                                )
                            })
                            .children(stages.into_iter().map(|(stage, jobs)| {
                                column()
                                    .gap_1()
                                    .child(
                                        label(stage.to_uppercase(), MUTED)
                                            .text_size(crate::tpx(10.5))
                                            .px_1(),
                                    )
                                    .children(jobs.into_iter().map(|job| {
                                        let (jsym, _, jfg, jbg) = job.status_display();
                                        let dur = job.formatted_duration();
                                        let is_sel = selected_job_id == Some(job.id);
                                        let job_click = job.clone();
                                        simple(
                                            ("pipe-job", job.id as usize),
                                            "",
                                            cx,
                                            move |app| {
                                                app.select_gitlab_job(job_click.clone());
                                            },
                                        )
                                        .w_full()
                                        .px_2()
                                        .py_1()
                                        .gap_1p5()
                                        .rounded_sm()
                                        .bg(rgb(if is_sel { SELECTED } else { 0x232731 }))
                                        .child(
                                            label(jsym, jfg)
                                                .px_1()
                                                .rounded_sm()
                                                .bg(rgb(jbg))
                                                .text_size(crate::tpx(10.))
                                                .flex_shrink_0(),
                                        )
                                        .child(
                                            label(job.name, TEXT)
                                                .text_size(crate::tpx(11.5))
                                                .flex_1()
                                                .min_w_0()
                                                .truncate(),
                                        )
                                        .child(
                                            label(dur, MUTED)
                                                .text_size(crate::tpx(10.5))
                                                .flex_shrink_0(),
                                        )
                                    }))
                            })),
                    )
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded_md()
                            .bg(rgb(0x181a20))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .child(
                                row()
                                    .px_3()
                                    .py_2()
                                    .justify_between()
                                    .items_center()
                                    .border_b_1()
                                    .border_color(rgb(BORDER))
                                    .child(
                                        label(
                                            viewer
                                                .selected_job
                                                .as_ref()
                                                .map(|j| format!("Job Log · {}", j.name))
                                                .unwrap_or_else(|| "Job Log".into()),
                                            TEXT,
                                        )
                                        .text_size(crate::tpx(12.)),
                                    )
                                    .when(!selected_job_url.is_empty(), |r| {
                                        r.child(outlined(
                                            simple(
                                                "pipe-open-job-web",
                                                "Open Job in Browser",
                                                cx,
                                                move |app| {
                                                    match gitlab::open_web_url(&selected_job_url) {
                                                        Ok(()) => {
                                                            app.notice = "Opened job in browser".into();
                                                            app.error = false;
                                                        }
                                                        Err(err) => {
                                                            app.notice = err;
                                                            app.error = true;
                                                        }
                                                    }
                                                },
                                            )
                                            .text_size(crate::tpx(11.)),
                                            false,
                                        ))
                                    }),
                            )
                            .child(
                                column()
                                    .id("pipe-job-log")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .p_2p5()
                                    .font_family(crate::code_font())
                                    .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_log_font))
                                    .child(if viewer.selected_job.is_none() {
                                        label(
                                            "Select a job on the left to inspect its read-only output log.",
                                            MUTED,
                                        )
                                        .into_any_element()
                                    } else if viewer.loading_log {
                                        label("Loading job log…", TEAL).into_any_element()
                                    } else if let Some(err) = viewer.log_error.as_ref() {
                                        label(err.clone(), 0xe88b8b).into_any_element()
                                    } else {
                                        let text = viewer.log_text.as_deref().unwrap_or("");
                                        let total_log_lines = text.lines().count();
                                        let lines: Vec<String> = text
                                            .lines()
                                            .rev()
                                            .take(400)
                                            .collect::<Vec<_>>()
                                            .into_iter()
                                            .rev()
                                            .map(str::to_string)
                                            .collect();
                                        if lines.is_empty() {
                                            label("(Log is empty)", MUTED).into_any_element()
                                        } else {
                                            column()
                                                .gap(px(1.))
                                                .when(total_log_lines > 400, |col| {
                                                    col.child(
                                                        label(
                                                            format!(
                                                                "Showing last 400 of {total_log_lines} lines (open job in browser for full log)"
                                                            ),
                                                            MUTED,
                                                        )
                                                        .pb_1()
                                                        .text_size(crate::tpx(10.5)),
                                                    )
                                                })
                                                .children(lines.into_iter().map(|line| {
                                                    gpui::div()
                                                        .text_color(rgb(TEXT))
                                                        .child(line)
                                                }))
                                                .into_any_element()
                                        }
                                    }),
                            ),
                    ),
            )
    }

    pub(crate) fn gitlab_issue_modal(&self, cx: &Context<Self>) -> Div {
        let Some(viewer) = self.gitlab_issue_viewer.as_ref() else {
            return column();
        };
        let issue = &viewer.issue;
        let web_url = issue.web_url.clone();
        let user_notes: Vec<gitlab::GitLabMrNote> = viewer
            .detail
            .as_ref()
            .map(|d| d.notes.iter().filter(|n| !n.system).cloned().collect())
            .unwrap_or_default();
        let assignees_str = if issue.assignees.is_empty() {
            None
        } else {
            Some(
                issue
                    .assignees
                    .iter()
                    .map(|a| a.display_name())
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        };
        let milestone_title = issue
            .milestone
            .as_ref()
            .map(|m| m.title.clone())
            .filter(|t| !t.trim().is_empty());

        column()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(PANEL))
            .text_size(crate::tpx(self.session.preferences.ui_metrics.gitlab_modal_font))
            .child(
                row()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .child(
                                label(
                                    format!("#{}", issue.iid),
                                    if issue.is_open() { GREEN } else { MUTED },
                                )
                                .text_size(crate::tpx(16.)),
                            )
                            .child(
                                label(issue.title.clone(), TEXT)
                                    .text_size(crate::tpx(16.))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(
                                label("READ-ONLY", 0xd8f5dc)
                                    .bg(rgb(0x284b3a))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .text_size(crate::tpx(10.))
                                    .flex_shrink_0(),
                            ),
                    )
                    .child(
                        row()
                            .gap_2()
                            .flex_shrink_0()
                            .when(!web_url.is_empty(), |r| {
                                r.child(outlined(
                                    simple(
                                        "issue-open-browser",
                                        "Open in Browser",
                                        cx,
                                        move |app| {
                                            match gitlab::open_web_url(&web_url) {
                                                Ok(()) => {
                                                    app.notice = "Opened issue in browser".into();
                                                    app.error = false;
                                                }
                                                Err(err) => {
                                                    app.notice = err;
                                                    app.error = true;
                                                }
                                            }
                                        },
                                    ),
                                    false,
                                ))
                            })
                            .child(outlined(
                                button("issue-close", "Close Tab", cx, |app, window, cx| {
                                    app.close_doc_tab(crate::DocTab::GitLabIssue, window, cx);
                                }),
                                false,
                            )),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .child(
                        label(
                            if issue.is_open() { "Open" } else { "Closed" },
                            if issue.is_open() { GREEN } else { MUTED },
                        )
                        .px_2()
                        .py(px(2.))
                        .rounded_sm()
                        .bg(rgb(if issue.is_open() { 0x224634 } else { 0x2e333d }))
                        .text_size(crate::tpx(11.)),
                    )
                    .child(
                        label(format!("by {}", issue.author.display_name()), MUTED)
                            .text_size(crate::tpx(11.5)),
                    )
                    .when_some(assignees_str, |r, a| {
                        r.child(label(format!("Assigned: {a}"), TEXT).text_size(crate::tpx(11.5)))
                    })
                    .when_some(milestone_title, |r, ms| {
                        r.child(
                            label(format!("Milestone: {ms}"), TEAL)
                                .px_1p5()
                                .py(px(1.))
                                .rounded_sm()
                                .bg(rgb(0x232934))
                                .text_size(crate::tpx(10.5)),
                        )
                    })
                    .children(issue.labels.iter().take(6).map(|lbl| {
                        label(lbl.clone(), 0xd0e2ff)
                            .px_1p5()
                            .py(px(1.))
                            .rounded_sm()
                            .bg(rgb(0x2b3b52))
                            .text_size(crate::tpx(10.5))
                    })),
            )
            .when_some(viewer.error.as_ref(), |col, err| {
                col.child(label(err.clone(), 0xe88b8b).text_size(crate::tpx(12.)))
            })
            .when(viewer.detail.as_ref().is_some_and(|detail| !detail.notes_complete), |col| {
                col.child(comments_missing())
            })
            .child(
                column()
                    .id("issue-modal-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_3()
                    .pr_1()
                    .child(
                        column()
                            .p_3()
                            .rounded_md()
                            .bg(rgb(0x1c1e24))
                            .border_1()
                            .border_color(rgb(BORDER))
                            .gap_2()
                            .child(label("Description", MUTED).text_size(crate::tpx(11.)))
                            .child(
                                match issue
                                    .description
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                {
                                    Some(md) => review::render_markdown(md).into_any_element(),
                                    None => label("No description provided.", MUTED)
                                        .text_size(crate::tpx(12.))
                                        .into_any_element(),
                                },
                            ),
                    )
                    .child(
                        column()
                            .gap_2()
                            .child(
                                label(
                                    if viewer.loading {
                                        "Comments (loading…)".to_string()
                                    } else {
                                        format!("Comments ({})", user_notes.len())
                                    },
                                    MUTED,
                                )
                                .text_size(crate::tpx(11.5)),
                            )
                            .when(!viewer.loading && user_notes.is_empty(), |col| {
                                col.child(label("No comments yet.", MUTED).text_size(crate::tpx(12.)))
                            })
                            .children(user_notes.into_iter().map(|note| {
                                column()
                                    .p_2p5()
                                    .rounded_md()
                                    .bg(rgb(0x1c1e24))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .gap_1p5()
                                    .child(
                                        label(note.author.display_name(), TEXT).text_size(crate::tpx(11.5)),
                                    )
                                    .child(review::render_markdown(&note.body))
                            })),
                    ),
            )
    }

}

fn comments_missing() -> Div {
    label("Some comments could not be loaded. Open this in the browser to see all of them.", 0xe0b25c)
        .debug_selector(|| "comments-missing".into())
        .text_size(crate::tpx(12.))
}

#[derive(Clone, Debug)]
enum MrSideBySideRow {
    Hunk(String),
    Pair {
        left_no: Option<u64>,
        left_text: String,
        left_removed: bool,
        right_no: Option<u64>,
        right_text: String,
        right_added: bool,
    },
}

fn parse_mr_side_by_side_rows(diff: &str) -> Vec<MrSideBySideRow> {
    let mut rows = Vec::new();
    let (mut old_no, mut new_no) = (1u64, 1u64);
    // The lines that name the file come before the first change. Later ones are part of the file.
    let mut in_file = false;
    let mut removed: Vec<(u64, String)> = Vec::new();
    let mut added: Vec<(u64, String)> = Vec::new();
    let flush = |rows: &mut Vec<MrSideBySideRow>,
                 removed: &mut Vec<(u64, String)>,
                 added: &mut Vec<(u64, String)>| {
        let count = removed.len().max(added.len());
        for idx in 0..count {
            let l = removed.get(idx);
            let r = added.get(idx);
            rows.push(MrSideBySideRow::Pair {
                left_no: l.map(|(n, _)| *n),
                left_text: l.map(|(_, s)| s.clone()).unwrap_or_default(),
                left_removed: l.is_some(),
                right_no: r.map(|(n, _)| *n),
                right_text: r.map(|(_, s)| s.clone()).unwrap_or_default(),
                right_added: r.is_some(),
            });
        }
        removed.clear();
        added.clear();
    };

    for raw in diff.replace("\r\n", "\n").replace('\r', "\n").lines() {
        if raw.starts_with("@@ -") {
            in_file = true;
            flush(&mut rows, &mut removed, &mut added);
            let mut fields = raw.split_whitespace().skip(1);
            old_no = fields
                .next()
                .and_then(|s| s.trim_start_matches('-').split(',').next()?.parse().ok())
                .unwrap_or(1);
            new_no = fields
                .next()
                .and_then(|s| s.trim_start_matches('+').split(',').next()?.parse().ok())
                .unwrap_or(1);
            rows.push(MrSideBySideRow::Hunk(raw.to_string()));
        } else if (!in_file && (raw.starts_with("+++") || raw.starts_with("---"))) || raw.starts_with("\\ ") {
            continue;
        } else if let Some(text) = raw.strip_prefix('-') {
            removed.push((old_no, text.to_string()));
            old_no += 1;
        } else if let Some(text) = raw.strip_prefix('+') {
            added.push((new_no, text.to_string()));
            new_no += 1;
        } else {
            flush(&mut rows, &mut removed, &mut added);
            let text = raw.strip_prefix(' ').unwrap_or(raw).to_string();
            rows.push(MrSideBySideRow::Pair {
                left_no: Some(old_no),
                left_text: text.clone(),
                left_removed: false,
                right_no: Some(new_no),
                right_text: text,
                right_added: false,
            });
            old_no += 1;
            new_no += 1;
        }
    }
    flush(&mut rows, &mut removed, &mut added);
    rows
}

fn discussion_matches_file(disc: &gitlab::GitLabDiscussion, ch: &gitlab::GitLabMrChange) -> bool {
    let Some(pos) = disc.position() else {
        return false;
    };
    let matches_path = |p: Option<&str>| {
        p.is_some_and(|path| {
            !path.is_empty() && (path == ch.new_path || path == ch.old_path)
        })
    };
    matches_path(pos.new_path.as_deref()) || matches_path(pos.old_path.as_deref())
}

fn render_inline_discussion_card(disc: &gitlab::GitLabDiscussion) -> Div {
    super::render_discussion_thread_card(disc, true, true)
}

/// How many rows of a file are shown at first, and how many more with each click.
const FIRST_ROWS: usize = 250;
const MORE_ROWS: usize = 1000;
/// The most characters of one line. Generated files can have everything on one line.
const LONGEST_LINE: usize = 4000;

/// Why a file has no changed lines to show.
fn no_lines(host: GitHost, ch: &gitlab::GitLabMrChange) -> Option<String> {
    let binary = ch.diff.trim_start().starts_with("Binary files ");
    if !ch.diff.trim().is_empty() && !binary {
        return None;
    }
    Some(if ch.too_large || ch.collapsed {
        format!("{} did not send these changes, because they are too large. Open the {} in the browser to see them.", host.name(), host.request())
    } else if binary {
        "This is a binary file, so there are no lines to show.".into()
    } else if ch.renamed_file {
        "The file was renamed. No changed lines were sent.".into()
    } else {
        "There are no changed lines to show. The file may be empty or binary, or only its permissions changed.".into()
    })
}

fn shown_line(text: &str) -> String {
    match text.char_indices().nth(LONGEST_LINE) {
        Some((end, _)) => format!("{}… ({} more characters)", &text[..end], text[end..].chars().count()),
        None => text.to_owned(),
    }
}

/// One row of the Changes tab.
#[derive(Debug)]
enum ChangeRow {
    File { file: usize, discussions: usize },
    Line(MrSideBySideRow),
    Discussion(usize),
    NoLines(String),
    More { file: usize, limit: usize, hidden: usize },
    End,
}

/// What the Changes tab shows, kept from one drawing to the next: reading the diffs again takes long.
#[derive(Debug)]
struct ChangeRows {
    changes: std::rc::Rc<Listing<gitlab::GitLabMrChange>>,
    discussions: Vec<gitlab::GitLabDiscussion>,
    shown_rows: HashMap<usize, usize>,
    rows: Vec<ChangeRow>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ChangeList {
    pub(crate) list: LongList,
    rows: std::cell::RefCell<Option<std::rc::Rc<ChangeRows>>>,
}

impl ChangeRows {
    fn new(
        host: GitHost,
        changes: std::rc::Rc<Listing<gitlab::GitLabMrChange>>,
        discussions: &[gitlab::GitLabDiscussion],
        shown_rows: &HashMap<usize, usize>,
    ) -> Self {
        let mut rows = Vec::new();
        for (file, change) in changes.iter().enumerate() {
            let limit = shown_rows.get(&file).copied().unwrap_or(FIRST_ROWS);
            add_file(&mut rows, host, file, change, discussions, limit);
        }
        Self { changes, discussions: discussions.to_vec(), shown_rows: shown_rows.clone(), rows }
    }
}

fn add_file(
    rows: &mut Vec<ChangeRow>,
    host: GitHost,
    file: usize,
    ch: &gitlab::GitLabMrChange,
    all_discussions: &[gitlab::GitLabDiscussion],
    limit: usize,
) {
    // Those that no line has taken yet. The rest are shown at the top of the file.
    let mut waiting: Vec<usize> = (0..all_discussions.len()).filter(|&at| discussion_matches_file(&all_discussions[at], ch)).collect();
    let discussions = waiting.len();
    let no_lines = no_lines(host, ch);
    let lines = if no_lines.is_some() { Vec::new() } else { parse_mr_side_by_side_rows(&ch.diff) };
    let hidden = lines.len().saturating_sub(limit);
    let mut shown = Vec::new();
    for line in lines.into_iter().take(limit) {
        let numbers = match &line {
            MrSideBySideRow::Pair { left_no, right_no, .. } => Some((*left_no, *right_no)),
            MrSideBySideRow::Hunk(_) => None,
        };
        shown.push(ChangeRow::Line(line));
        // An inline discussion comes right below its old or new line.
        if let Some((left_no, right_no)) = numbers {
            waiting.retain(|&at| {
                let here = all_discussions[at].position().is_some_and(|pos| match pos.new_line {
                    Some(line) => right_no == Some(line),
                    None => pos.old_line.is_some() && pos.old_line == left_no,
                });
                if here {
                    shown.push(ChangeRow::Discussion(at));
                }
                !here
            });
        }
    }
    rows.push(ChangeRow::File { file, discussions });
    rows.extend(waiting.into_iter().map(ChangeRow::Discussion));
    rows.append(&mut shown);
    rows.extend(no_lines.map(ChangeRow::NoLines));
    if hidden > 0 {
        rows.push(ChangeRow::More { file, limit, hidden });
    }
    rows.push(ChangeRow::End);
}

fn mr_changes(viewer: &crate::GitLabMrViewerState, discussions: &[gitlab::GitLabDiscussion], cx: &Context<App>) -> Div {
    let host = viewer.mr.host;
    let note = |text: String, color: u32| label(text, color).flex_shrink_0().text_size(crate::tpx(12.)).whitespace_normal();
    column()
        .flex_1()
        .min_h_0()
        .gap_3()
        .pr_1()
        .when(viewer.changes_rx.is_some(), |col| col.child(note("Loading changed files…".into(), MUTED)))
        .when_some(viewer.changes_error.clone(), |col, error| col.child(note(error, 0xe88b8b)))
        .when_some(viewer.changes.as_ref(), |col, changes| {
            if changes.is_empty() {
                return col.child(note(format!("No file diffs returned for this {}.", host.request()), MUTED));
            }
            let mut kept = viewer.change_list.rows.borrow_mut();
            let rows = match kept.as_ref().filter(|kept| {
                std::rc::Rc::ptr_eq(&kept.changes, changes) && kept.discussions == discussions && kept.shown_rows == viewer.shown_rows
            }) {
                Some(rows) => rows.clone(),
                None => kept.insert(std::rc::Rc::new(ChangeRows::new(host, changes.clone(), discussions, &viewer.shown_rows))).clone(),
            };
            col.when_some(gitlab::missing_files(host, changes), |col, text| {
                col.child(note(format!("{text} Open it in the browser to see the rest."), 0xe0b25c).debug_selector(|| "files-missing".into()))
            })
            .child(long_list(&viewer.change_list.list, rows.rows.len(), cx, move |_, index, cx| {
                change_row(&rows, index, cx).debug_selector(move || format!("mr-row-{index}")).into_any_element()
            }))
        })
}

fn change_row(shown: &ChangeRows, index: usize, cx: &Context<App>) -> Div {
    // Each row draws its part of the frame around the file.
    let part = || column().w_full().bg(rgb(0x1c1e24)).border_l_1().border_r_1().border_color(rgb(BORDER));
    match shown.rows.get(index) {
        Some(ChangeRow::File { file, discussions }) => part()
            .rounded_t_md()
            .border_t_1()
            .pb_1()
            .child(file_header(&shown.changes[*file], *discussions)),
        Some(ChangeRow::Line(line)) => part().child(line_row(line)),
        Some(ChangeRow::Discussion(at)) => part().child(render_inline_discussion_card(&shown.discussions[*at])),
        Some(ChangeRow::NoLines(reason)) => {
            part().child(label(reason.clone(), MUTED).px_2p5().py_1().text_size(crate::tpx(11.)).whitespace_normal())
        }
        Some(&ChangeRow::More { file, limit, hidden }) => {
            let more = hidden.min(MORE_ROWS);
            let text = if more == hidden { format!("Show the other {more} rows") } else { format!("Show {more} more rows ({hidden} hidden)") };
            part().child(
                row().px_2().pt_1().child(outlined(
                    simple(("mr-more-rows", file), text, cx, move |app| {
                        if let Some(viewer) = app.gitlab_mr_viewer.as_mut() {
                            viewer.shown_rows.insert(file, limit + MORE_ROWS);
                        }
                    })
                    .debug_selector(move || format!("mr-more-rows-{file}"))
                    .text_size(crate::tpx(11.)),
                    false,
                )),
            )
        }
        Some(ChangeRow::End) => column().w_full().pb_3().child(part().h(px(6.)).rounded_b_md().border_b_1()),
        None => column(),
    }
}

fn file_header(ch: &gitlab::GitLabMrChange, discussions: usize) -> Div {
    let badge = if ch.new_file {
        ("Added", GREEN)
    } else if ch.deleted_file {
        ("Deleted", 0xe88b8b)
    } else if ch.renamed_file {
        ("Renamed", 0xe0b25c)
    } else {
        ("Modified", TEAL)
    };
    let path_label = if ch.renamed_file && ch.old_path != ch.new_path {
        format!("{} → {}", ch.old_path, ch.new_path)
    } else if !ch.new_path.is_empty() {
        ch.new_path.clone()
    } else {
        ch.old_path.clone()
    };
    row()
        .px_2p5()
        .py_1p5()
        .gap_2()
        .items_center()
        .border_b_1()
        .border_color(rgb(BORDER))
        .child(label(badge.0, badge.1).text_size(crate::tpx(10.5)))
        .child(
            label(path_label, TEXT)
                .font_family(crate::code_font())
                .text_size(crate::tpx(11.5))
                .flex_1()
                .truncate(),
        )
        .when(discussions > 0, |r| {
            r.child(
                label(
                    format!(
                        "{} discussion{}",
                        discussions,
                        if discussions == 1 { "" } else { "s" }
                    ),
                    TEAL,
                )
                .text_size(crate::tpx(10.5)),
            )
        })
}

fn line_row(line: &MrSideBySideRow) -> Div {
    match line {
        MrSideBySideRow::Hunk(header) => {
            gpui::div()
                .w_full()
                .px_2()
                .py_0p5()
                .bg(rgb(0x1f2b3a))
                .text_color(rgb(TEAL))
                .font_family(crate::code_font())
                .text_size(crate::tpx(10.5))
                .child(header.clone())
        }
        MrSideBySideRow::Pair { left_no, left_text, left_removed, right_no, right_text, right_added } => {
            let left_bg = if *left_removed {
                0x3a2226
            } else if left_no.is_none() {
                0x17191f
            } else {
                0x1c1e24
            };
            let right_bg = if *right_added {
                0x1f3628
            } else if right_no.is_none() {
                0x17191f
            } else {
                0x1c1e24
            };
            let left_fg = if *left_removed { 0xffd2d2 } else { TEXT };
            let right_fg = if *right_added { 0xd8f5dc } else { TEXT };
            let left_num = left_no.map(|n| n.to_string()).unwrap_or_default();
            let right_num = right_no.map(|n| n.to_string()).unwrap_or_default();
            // Not a `row`, so that both sides are as high as the longer one.
            gpui::div()
                .flex()
                .w_full()
                .min_w_0()
                .font_family(crate::code_font())
                .text_size(crate::tpx(11.))
                .child(
                    gpui::div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .bg(rgb(left_bg))
                        .border_r_1()
                        .border_color(rgb(BORDER))
                        .child(
                            gpui::div()
                                .w(px(42.))
                                .flex_shrink_0()
                                .px_1p5()
                                .text_color(rgb(MUTED))
                                .child(left_num),
                        )
                        .child(
                            gpui::div()
                                .flex_1()
                                .min_w_0()
                                .px_1()
                                .text_color(rgb(left_fg))
                                .whitespace_normal()
                                .child(shown_line(left_text)),
                        ),
                )
                .child(
                    gpui::div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .bg(rgb(right_bg))
                        .child(
                            gpui::div()
                                .w(px(42.))
                                .flex_shrink_0()
                                .px_1p5()
                                .text_color(rgb(MUTED))
                                .child(right_num),
                        )
                        .child(
                            gpui::div()
                                .flex_1()
                                .min_w_0()
                                .px_1()
                                .text_color(rgb(right_fg))
                                .whitespace_normal()
                                .child(shown_line(right_text)),
                        ),
                )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_lines_says_why() {
        let change = |json: &str| serde_json::from_str::<gitlab::GitLabMrChange>(json).unwrap();
        let why = |json: &str| no_lines(GitHost::GitLab, &change(json)).unwrap_or_default();
        assert!(why(r#"{"new_path":"a","diff":"","too_large":true}"#).contains("too large"));
        assert!(why(r#"{"new_path":"a","diff":"","collapsed":true}"#).contains("Open the merge request in the browser"));
        assert!(why(r#"{"new_path":"a","diff":"Binary files a/a and b/a differ\n"}"#).contains("binary file"));
        assert!(why(r#"{"new_path":"b","old_path":"a","diff":"","renamed_file":true}"#).contains("renamed"));
        assert!(why(r#"{"new_path":"a","diff":""}"#).contains("permissions"));
        assert_eq!(why(r#"{"new_path":"a","diff":"@@ -1 +1 @@\n-a\n+b"}"#), "");
    }

    #[test]
    fn only_a_huge_line_is_shortened() {
        assert_eq!(shown_line("é"), "é");
        assert!(shown_line(&"é".repeat(LONGEST_LINE + 3)).ends_with("é… (3 more characters)"));
    }

    #[test]
    fn changed_lines_that_look_like_file_names_are_kept() {
        let diff = "--- a/list.sql\n+++ b/list.sql\n@@ -4,2 +4,2 @@\n same\n--- old note\n+++ counter\n\\ No newline at end of file\n";
        let rows = parse_mr_side_by_side_rows(diff);
        assert_eq!(rows.len(), 3, "{rows:?}");
        let MrSideBySideRow::Pair { left_no, left_text, left_removed, right_no, right_text, right_added } = &rows[2] else {
            panic!("{rows:?}")
        };
        assert_eq!((left_no, left_text.as_str(), left_removed), (&Some(5), "-- old note", &true));
        assert_eq!((right_no, right_text.as_str(), right_added), (&Some(5), "++ counter", &true));
    }
}
