use super::*;
use crate::gitlab::{GitLabIssue, GitLabMergeRequest, LaunchpadMrBucket};
use gpui::{div, SharedString};

pub(crate) const LAUNCHPAD_SECTIONS: [&str; 5] = [
    "All",
    "Merge Requests",
    "Issues",
    "WIPs",
    "Snoozed",
];

pub(crate) const LAUNCHPAD_INVOLVEMENTS: [&str; 4] = [
    "Mine",
    "Created by Me",
    "Assigned to Me",
    "Needs my review",
];

pub(crate) fn mr_matches_filters(
    mr: &GitLabMergeRequest,
    username: &str,
    involvement: &str,
    query: &str,
) -> bool {
    let inv_ok = match involvement {
        "Created by Me" => mr.is_authored_by(username),
        "Assigned to Me" => mr.is_assigned_to(username),
        "Needs my review" => mr.is_reviewer(username),
        _ => true,
    };
    if !inv_ok {
        return false;
    }
    if query.is_empty() {
        return true;
    }
    let project = mr.project_path();
    let iid_str = mr.number();
    [
        mr.title.as_str(),
        project.as_str(),
        iid_str.as_str(),
        mr.source_branch.as_str(),
        mr.target_branch.as_str(),
        mr.author.username.as_str(),
        mr.author.name.as_str(),
    ]
    .iter()
    .any(|s| s.to_lowercase().contains(query))
        || mr.labels.iter().any(|l| l.to_lowercase().contains(query))
}

pub(crate) fn issue_matches_filters(
    issue: &GitLabIssue,
    username: &str,
    involvement: &str,
    query: &str,
) -> bool {
    let inv_ok = match involvement {
        "Created by Me" => issue.is_authored_by(username),
        "Assigned to Me" => issue.is_assigned_to(username),
        "Needs my review" => false,
        _ => true,
    };
    if !inv_ok {
        return false;
    }
    if query.is_empty() {
        return true;
    }
    let project = issue.project_path();
    let iid_str = format!("#{}", issue.iid);
    [
        issue.title.as_str(),
        project.as_str(),
        iid_str.as_str(),
        issue.author.username.as_str(),
        issue.author.name.as_str(),
    ]
    .iter()
    .any(|s| s.to_lowercase().contains(query))
        || issue.labels.iter().any(|l| l.to_lowercase().contains(query))
}

fn short_updated_date(iso: &str) -> &str {
    iso.split('T').next().unwrap_or("")
}

impl App {
    pub(crate) fn launchpad_open_count(&self) -> usize {
        let Some(data) = &self.launchpad_data else {
            return 0;
        };
        let snoozed = &self.session.launchpad_snoozed;
        let mrs = data
            .merge_requests
            .iter()
            .filter(|mr| !snoozed.contains(&mr.launchpad_key()))
            .count();
        let issues = data
            .issues
            .iter()
            .filter(|issue| !snoozed.contains(&issue.launchpad_key()))
            .count();
        mrs + issues
    }

    fn launchpad_username(&self, host: GitHost) -> &str {
        self.launchpad_data
            .as_ref()
            .and_then(|data| data.username(host))
            .or(self.session.preferences.host(host).connected_username.as_deref())
            .unwrap_or("")
    }

    /// What the connected services call a request to merge.
    pub(crate) fn requests_label(&self) -> &'static str {
        match self.enabled_hosts()[..] {
            [GitHost::GitHub] => "Pull Requests",
            [_, _] => "Merge & Pull Requests",
            _ => "Merge Requests",
        }
    }

    pub(crate) fn launchpad_view(&self, cx: &Context<Self>) -> Div {
        let data = self.launchpad_data.as_ref();
        // You can have a different name on each service.
        let username = |host| self.launchpad_username(host);
        let query = self.launchpad_search.trim().to_lowercase();
        let section = self.launchpad_section;
        let involvement = self.launchpad_involvement;
        let pinned = &self.session.launchpad_pinned;
        let snoozed = &self.session.launchpad_snoozed;

        let all_requests = data.map_or(&[][..], |d| &d.merge_requests);
        let all_found_issues = data.map_or(&[][..], |d| &d.issues);
        let all_mrs: Vec<&GitLabMergeRequest> = data
            .map(|d| d.merge_requests.iter().collect())
            .unwrap_or_default();
        let all_issues: Vec<&GitLabIssue> = data
            .map(|d| d.issues.iter().collect())
            .unwrap_or_default();

        let active_mrs: Vec<&GitLabMergeRequest> = all_mrs
            .iter()
            .copied()
            .filter(|mr| !snoozed.contains(&mr.launchpad_key()))
            .collect();
        let active_issues: Vec<&GitLabIssue> = all_issues
            .iter()
            .copied()
            .filter(|issue| !snoozed.contains(&issue.launchpad_key()))
            .collect();
        let snoozed_mrs: Vec<&GitLabMergeRequest> = all_mrs
            .iter()
            .copied()
            .filter(|mr| snoozed.contains(&mr.launchpad_key()))
            .collect();
        let snoozed_issues: Vec<&GitLabIssue> = all_issues
            .iter()
            .copied()
            .filter(|issue| snoozed.contains(&issue.launchpad_key()))
            .collect();

        let wip_repos: Vec<(String, String, usize)> = self
            .session
            .open_tabs
            .iter()
            .chain(self.session.paths.iter())
            .fold(Vec::<String>::new(), |mut acc, p| {
                if !acc.contains(p) {
                    acc.push(p.clone());
                }
                acc
            })
            .into_iter()
            .filter_map(|path| {
                let summary = self.repo_summaries.get(&path)?;
                if summary.wip_count == 0 {
                    return None;
                }
                if !query.is_empty()
                    && !git::name(&path).to_lowercase().contains(&query)
                    && !summary.branch.to_lowercase().contains(&query)
                {
                    return None;
                }
                Some((path, summary.branch.clone(), summary.wip_count))
            })
            .collect();

        let total_mr_count = active_mrs.len();
        let total_issue_count = active_issues.len();
        let total_wip_count = wip_repos.len();
        let total_snoozed_count = snoozed_mrs.len() + snoozed_issues.len();
        let total_all_count = total_mr_count + total_issue_count + total_wip_count;

        let section_count = |name: &str| -> usize {
            match name {
                "All" => total_all_count,
                "Merge Requests" => total_mr_count,
                "Issues" => total_issue_count,
                "WIPs" => total_wip_count,
                "Snoozed" => total_snoozed_count,
                _ => 0,
            }
        };

        let filtered_mrs: Vec<&GitLabMergeRequest> = active_mrs
            .iter()
            .copied()
            .filter(|mr| mr_matches_filters(mr, username(mr.host), involvement, &query))
            .collect();
        let filtered_issues: Vec<&GitLabIssue> = active_issues
            .iter()
            .copied()
            .filter(|issue| issue_matches_filters(issue, username(issue.host), involvement, &query))
            .collect();
        let filtered_snoozed_mrs: Vec<&GitLabMergeRequest> = snoozed_mrs
            .iter()
            .copied()
            .filter(|mr| mr_matches_filters(mr, username(mr.host), "Mine", &query))
            .collect();
        let filtered_snoozed_issues: Vec<&GitLabIssue> = snoozed_issues
            .iter()
            .copied()
            .filter(|issue| issue_matches_filters(issue, username(issue.host), "Mine", &query))
            .collect();

        let connected = self.any_host_enabled() || self.launchpad_data.is_some();
        let requests = self.requests_label();
        let accounts: Vec<String> = GitHost::ALL
            .into_iter()
            .filter(|host| {
                self.session.preferences.host(*host).enabled
                    || data.is_some_and(|data| data.username(*host).is_some())
            })
            .map(|host| match username(host) {
                "" => format!("{} connected", host.name()),
                name => format!("{} · @{name}", host.name()),
            })
            .collect();

        let sidebar = column()
            .w(px(215.))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(BORDER))
            .p_3()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .pb_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(icons::icon("icons/cloud.svg", 16., TEAL))
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .child(label("Launchpad", TEXT).text_size(crate::tpx(14.)))
                            .when(accounts.is_empty(), |names| {
                                names.child(label("Not connected", MUTED).text_size(crate::tpx(11.)))
                            })
                            .children(accounts.into_iter().map(|account| {
                                label(account, MUTED).text_size(crate::tpx(11.)).truncate()
                            })),
                    ),
            )
            .child(
                column()
                    .gap_1()
                    .children(LAUNCHPAD_SECTIONS.into_iter().map(|sec| {
                        let active = section == sec;
                        let count = section_count(sec);
                        row()
                            .id(SharedString::from(format!("lp-sec:{sec}")))
                            .h(crate::room(30.))
                            .px_2p5()
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(rgb(if active { SELECTED } else { PANEL }))
                            .when(!active, |r| r.hover(|s| s.bg(rgb(0x282d38))))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.launchpad_section = sec;
                                if sec == "WIPs" || sec == "All" {
                                    app.refresh_repo_summaries();
                                }
                                cx.notify();
                            }))
                            .child(
                                label(if sec == "Merge Requests" { requests } else { sec }, if active { TEXT } else { MUTED })
                                    .text_size(crate::tpx(12.5))
                                    .flex_1(),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .bg(rgb(if active { HEADER } else { BACKGROUND }))
                                    .text_size(crate::tpx(10.5))
                                    .text_color(rgb(if count > 0 { TEXT } else { MUTED }))
                                    .child(count.to_string()),
                            )
                    })),
            )
            .child(spacer())
            .child(
                outlined(
                    simple("lp-settings", "Integration Settings…", cx, |app| {
                        app.open_integration(app.enabled_hosts().first().copied().unwrap_or_default());
                    }),
                    false,
                )
                .w_full()
                .justify_center()
                .text_size(crate::tpx(11.5)),
            );

        let search_focused = self.editing == Some(Field::LaunchpadSearch);
        let top_bar = row()
            .flex_wrap()
            .flex_shrink_0()
            .px_4()
            .py_2p5()
            .gap_2()
            .bg(rgb(HEADER))
            .border_b_1()
            .border_color(rgb(BORDER))
            .when(matches!(section, "All" | "Merge Requests" | "Issues"), |bar| {
                bar.child(
                    row()
                        .flex_wrap()
                        .gap_1()
                        .children(
                            LAUNCHPAD_INVOLVEMENTS
                                .into_iter()
                                .filter(|inv| !(section == "Issues" && *inv == "Needs my review"))
                                .map(|inv| {
                                    let active = involvement == inv;
                                    simple(
                                        SharedString::from(format!("lp-inv:{inv}")),
                                        inv,
                                        cx,
                                        move |app| {
                                            app.launchpad_involvement = inv;
                                        },
                                    )
                                    .h(crate::room(26.))
                                    .px_2p5()
                                    .rounded_sm()
                                    .text_size(crate::tpx(11.5))
                                    .bg(rgb(if active { SELECTED } else { PANEL }))
                                    .border_1()
                                    .border_color(rgb(if active { TEAL } else { BORDER }))
                                    .text_color(rgb(if active { TEXT } else { MUTED }))
                                }),
                        ),
                )
            })
            .child(
                row()
                    .flex_1()
                    .min_w(px(160.))
                    .max_w(px(340.))
                    .h(crate::room(26.))
                    .px_2()
                    .gap_1p5()
                    .rounded_sm()
                    .bg(rgb(BACKGROUND))
                    .border_1()
                    .border_color(rgb(if search_focused { 0x5b82c4 } else { BORDER }))
                    .text_size(crate::tpx(11.5))
                    .child(
                        self.borderless_input(
                            Field::LaunchpadSearch,
                            "Search…",
                            &self.launchpad_search,
                            false,
                            cx,
                        )
                        .flex_1()
                        .h_full(),
                    )
                    .when(self.launchpad_search.is_empty(), |r| {
                        r.child(icons::icon("icons/search.svg", 12., MUTED))
                    })
                    .when(!self.launchpad_search.is_empty(), |r| {
                        r.child(
                            simple("lp-clear-search", "×", cx, |app| {
                                app.launchpad_search.clear();
                            })
                            .px_1()
                            .text_color(rgb(MUTED)),
                        )
                    }),
            )
            .child(spacer())
            .when_some(self.launchpad_last_updated.as_ref(), |bar, ts| {
                bar.child(
                    label(format!("Updated {ts}"), MUTED)
                        .text_size(crate::tpx(11.))
                        .pr_1(),
                )
            })
            .child(
                outlined(
                    simple(
                        "lp-refresh",
                        if self.launchpad_loading {
                            "Refreshing…"
                        } else {
                            "Refresh Data"
                        },
                        cx,
                        |app| {
                            app.fetch_launchpad(true);
                            app.refresh_repo_summaries();
                        },
                    ),
                    false,
                )
                .h(crate::room(26.))
                .text_size(crate::tpx(11.5)),
            );

        let mut content = column()
            .flex_1()
            .min_h_0();
        let mut rows = Rows::default();

        if let Some(err) = &self.launchpad_error {
            content = content.child(
                row()
                    .m_4()
                    .flex_shrink_0()
                    .p_3()
                    .gap_3()
                    .rounded_md()
                    .bg(rgb(0x311f24))
                    .border_1()
                    .border_color(rgb(0x8c3c46))
                    .child(
                        label(err.clone(), 0xf28b82)
                            .text_size(crate::tpx(12.))
                            .flex_1(),
                    )
                    .child(outlined(
                        simple("lp-retry", "Retry", cx, |app| {
                            app.fetch_launchpad(true);
                        }),
                        false,
                    )),
            );
        }

        if !connected && section != "WIPs" {
            content = content.child(
                column()
                    .m_4()
                    .flex_shrink_0()
                    .p_6()
                    .gap_3()
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .max_w(px(520.))
                    .child(
                        row()
                            .gap_2()
                            .child(icons::icon("icons/cloud.svg", 18., TEAL))
                            .child(
                                label("Connect GitLab or GitHub to populate Launchpad", TEXT)
                                    .text_size(crate::tpx(15.)),
                            ),
                    )
                    .child(
                        label(
                            "Launchpad gathers your open merge requests, pull requests and issues across all projects in one place (strictly read-only).",
                            MUTED,
                        )
                        .text_size(crate::tpx(12.5)),
                    )
                    .child(
                        row().pt_1().gap_2().children(GitHost::ALL.into_iter().map(|host| {
                            button(
                                SharedString::from(format!("lp-connect:{}", host.name())),
                                format!("Connect {}…", host.name()),
                                cx,
                                move |app, _, _| app.open_integration(host),
                            )
                            .bg(rgb(0x285f6b))
                            .border_color(rgb(TEAL))
                            .text_color(rgb(TEXT))
                        })),
                    ),
            );
        } else if self.launchpad_loading && self.launchpad_data.is_none() && section != "WIPs" {
            content = content.child(
                column()
                    .m_4()
                    .flex_shrink_0()
                    .p_6()
                    .gap_2()
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(
                        label(
                            format!("Loading your open {} and issues…", requests.to_lowercase()),
                            MUTED,
                        )
                        .text_size(crate::tpx(13.)),
                    ),
            );
        } else {
            // Pinned items section (for All / Merge Requests / Issues)
            if matches!(section, "All" | "Merge Requests" | "Issues") {
                let pinned_mrs: Vec<&GitLabMergeRequest> = if matches!(section, "All" | "Merge Requests") {
                    filtered_mrs
                        .iter()
                        .copied()
                        .filter(|mr| pinned.contains(&mr.launchpad_key()))
                        .collect()
                } else {
                    Vec::new()
                };
                let pinned_issues: Vec<&GitLabIssue> = if matches!(section, "All" | "Issues") {
                    filtered_issues
                        .iter()
                        .copied()
                        .filter(|issue| pinned.contains(&issue.launchpad_key()))
                        .collect()
                } else {
                    Vec::new()
                };
                if !pinned_mrs.is_empty() || !pinned_issues.is_empty() {
                    let count = pinned_mrs.len() + pinned_issues.len();
                    rows.header("Pinned", count, TEAL);
                    for mr in pinned_mrs {
                        rows.request(place(all_requests, mr), true, false);
                    }
                    for issue in pinned_issues {
                        rows.issue(place(all_found_issues, issue), true, false);
                    }
                }
            }

            // Merge Requests grouped by LaunchpadMrBucket
            if matches!(section, "All" | "Merge Requests") {
                let mut any_mr = false;
                for bucket in LaunchpadMrBucket::ORDER {
                    let items: Vec<&GitLabMergeRequest> = filtered_mrs
                        .iter()
                        .copied()
                        .filter(|mr| {
                            !pinned.contains(&mr.launchpad_key())
                                && mr.launchpad_bucket(username(mr.host)) == bucket
                        })
                        .collect();
                    if items.is_empty() {
                        continue;
                    }
                    any_mr = true;
                    rows.header(bucket.title(), items.len(), bucket.accent());
                    for mr in items {
                        rows.request(place(all_requests, mr), false, false);
                    }
                }
                if section == "Merge Requests" && !any_mr && filtered_mrs.is_empty() {
                    rows.empty(
                        &if query.is_empty() {
                            format!("No Open {requests}")
                        } else {
                            format!("No Matching {requests}")
                        },
                        if query.is_empty() {
                            "Nothing open matches the current filter."
                        } else {
                            "Try a different search term or involvement filter."
                        },
                    );
                }
            }

            // Issues grouped by Assigned to Me / Created by Me / Other
            if matches!(section, "All" | "Issues") {
                let unpinned_issues: Vec<&GitLabIssue> = filtered_issues
                    .iter()
                    .copied()
                    .filter(|issue| !pinned.contains(&issue.launchpad_key()))
                    .collect();
                let assigned: Vec<&GitLabIssue> = unpinned_issues
                    .iter()
                    .copied()
                    .filter(|issue| issue.is_assigned_to(username(issue.host)))
                    .collect();
                let created_only: Vec<&GitLabIssue> = unpinned_issues
                    .iter()
                    .copied()
                    .filter(|issue| !issue.is_assigned_to(username(issue.host)))
                    .collect();
                if !assigned.is_empty() {
                    rows.header("Issues · Assigned to Me", assigned.len(), 0x5fa8f5);
                    for issue in assigned {
                        rows.issue(place(all_found_issues, issue), false, false);
                    }
                }
                if !created_only.is_empty() {
                    rows.header("Issues · Created by Me", created_only.len(), 0x9a86fd);
                    for issue in created_only {
                        rows.issue(place(all_found_issues, issue), false, false);
                    }
                }
                if section == "Issues" && filtered_issues.is_empty() {
                    rows.empty(
                        if query.is_empty() {
                            "No Open Issues"
                        } else {
                            "No Matching Issues"
                        },
                        if query.is_empty() {
                            "No open issues match the current filter."
                        } else {
                            "Try a different search term or involvement filter."
                        },
                    );
                }
            }

            // WIPs (local uncommitted changes across open/known repos)
            if matches!(section, "All" | "WIPs") {
                if !wip_repos.is_empty() {
                    rows.header("Work in Progress (Local)", wip_repos.len(), 0xf0b866);
                    for (idx, (path, branch, count)) in wip_repos.iter().enumerate() {
                        let (path, branch, count) = (path.clone(), branch.clone(), *count);
                        rows.item(move |_, cx| wip_row(idx, &path, &branch, count, cx).into_any_element());
                    }
                } else if section == "WIPs" {
                    rows.empty(
                        "No Work in Progress",
                        "No local uncommitted changes detected across your known repositories.",
                    );
                }
            }

            // Snoozed items
            if section == "Snoozed" {
                if filtered_snoozed_mrs.is_empty() && filtered_snoozed_issues.is_empty() {
                    rows.empty(
                        "No Snoozed Items",
                        "Use Snooze on any request or issue to temporarily clear it from your active Launchpad view.",
                    );
                } else {
                    let count = filtered_snoozed_mrs.len() + filtered_snoozed_issues.len();
                    rows.header("Snoozed", count, MUTED);
                    for mr in filtered_snoozed_mrs {
                        let is_pinned = pinned.contains(&mr.launchpad_key());
                        rows.request(place(all_requests, mr), is_pinned, true);
                    }
                    for issue in filtered_snoozed_issues {
                        let is_pinned = pinned.contains(&issue.launchpad_key());
                        rows.issue(place(all_found_issues, issue), is_pinned, true);
                    }
                }
            }

            if section == "All"
                && filtered_mrs.is_empty()
                && filtered_issues.is_empty()
                && wip_repos.is_empty()
            {
                rows.empty(
                    "No Items",
                    "No open requests, issues, or local work in progress match the current filter.",
                );
            }
        }

        if !rows.0.is_empty() {
            let rows = rows.0;
            // The last one is the space at the end.
            content = content.child(super::long_list(&self.launchpad_list, rows.len() + 1, cx, move |app, index, cx| {
                match rows.get(index) {
                    Some(draw) => draw(app, cx),
                    None => div().h(px(16.)).into_any_element(),
                }
            }));
        }

        row()
            .flex_1()
            .min_h_0()
            .bg(rgb(BACKGROUND))
            .child(sidebar)
            .child(column().flex_1().min_w_0().h_full().child(top_bar).child(content))
            .when_some(self.launchpad_selected_mr.as_ref(), |layout, selected_mr| {
                layout.child(self.launchpad_mr_context_panel(selected_mr, cx))
            })
    }

    fn launchpad_mr_context_panel(
        &self,
        mr: &GitLabMergeRequest,
        cx: &Context<Self>,
    ) -> Div {
        let key = mr.launchpad_key();
        let project = mr.project_path();
        let status = mr.status_label();
        let status_color = mr.launchpad_bucket(self.launchpad_username(mr.host)).accent();
        let clone_mr = mr.clone();
        let open_tab_mr = mr.clone();
        let web_url = mr.web_url.clone();
        let count = self.launchpad_mr_discussions.get(&key).map_or(0, Vec::len);

        column()
            .w(px(400.))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(PANEL))
            .border_l_1()
            .border_color(rgb(BORDER))
            .child(
                column()
                    .p_3()
                    .gap_2()
                    .bg(rgb(HEADER))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                label(
                                    format!("{project}{}", mr.number()),
                                    TEAL,
                                )
                                .text_size(crate::tpx(11.5))
                                .flex_1()
                                .truncate(),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .bg(rgb(BACKGROUND))
                                    .border_1()
                                    .border_color(rgb(status_color))
                                    .text_size(crate::tpx(10.5))
                                    .text_color(rgb(status_color))
                                    .child(status),
                            )
                            .child(
                                simple("lp-ctx-close", "×", cx, |app| {
                                    app.launchpad_selected_mr = None;
                                })
                                .px_1()
                                .text_color(rgb(MUTED)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(crate::tpx(13.5))
                            .text_color(rgb(TEXT))
                            .child(mr.title.clone()),
                    )
                    .child(
                        label(
                            format!(
                                "{} → {} · {}",
                                mr.source_branch,
                                mr.target_branch,
                                mr.author.display_name()
                            ),
                            MUTED,
                        )
                        .text_size(crate::tpx(11.))
                        .truncate(),
                    )
                    .child(
                        row()
                            .gap_1p5()
                            .pt_1()
                            .child(
                                button("lp-ctx-clone", "Clone this repo", cx, move |app, _, _| {
                                    app.clone_launchpad_mr_repo(&clone_mr);
                                })
                                .h(crate::room(26.))
                                .px_2p5()
                                .bg(rgb(0x285f6b))
                                .border_color(rgb(TEAL))
                                .text_color(rgb(TEXT))
                                .text_size(crate::tpx(11.5)),
                            )
                            .child(
                                outlined(
                                    simple("lp-ctx-open-tab", "Open in Tab", cx, move |app| {
                                        app.open_gitlab_mr_in_project(
                                            open_tab_mr.project_ref(),
                                            open_tab_mr.clone(),
                                        );
                                    }),
                                    false,
                                )
                                .h(crate::room(26.))
                                .text_size(crate::tpx(11.5)),
                            )
                            .when(!web_url.is_empty(), |r| {
                                r.child(
                                    outlined(
                                        simple("lp-ctx-web", "Browser", cx, move |app| {
                                            if let Err(err) = gitlab::open_web_url(&web_url) {
                                                app.notice = err;
                                                app.error = true;
                                            }
                                        }),
                                        false,
                                    )
                                    .h(crate::room(26.))
                                    .text_size(crate::tpx(11.5)),
                                )
                            }),
                    ),
            )
            // The description, a heading, and the discussions.
            .child(
                super::long_list(&self.launchpad_request_list, count + 2, cx, move |app, index, cx| {
                    let Some(mr) = app.launchpad_selected_mr.as_ref() else {
                        return gpui::Empty.into_any_element();
                    };
                    let row = div().w_full().px_3().pb_3();
                    match index {
                        0 => row.pt_3().child(request_context(mr)),
                        1 => row.child(app.launchpad_discussions_heading(mr, cx)),
                        _ => {
                            let place = index - 2;
                            let thread = app.launchpad_mr_discussions.get(&key).and_then(|list| list.get(place));
                            row.debug_selector(move || format!("lp-comment-{place}"))
                                .children(thread.map(|thread| super::render_discussion_thread_card(thread, true, false)))
                        }
                    }
                    .into_any_element()
                }),
            )
    }

    fn launchpad_discussions_heading(&self, mr: &GitLabMergeRequest, cx: &Context<Self>) -> Div {
        let key = mr.launchpad_key();
        let refresh_mr = mr.clone();
        let loading = self.launchpad_mr_discussions_loading.as_deref() == Some(key.as_str());
        let error = self.launchpad_mr_discussions_error.as_ref().filter(|(of, _)| *of == key).map(|(_, error)| error.clone());
        let discussions = self.launchpad_mr_discussions.get(&key);
        let unresolved = discussions.map_or(0, |list| list.iter().filter(|d| d.is_resolvable() && !d.is_resolved()).count());
        column()
            .gap_3()
            .child(
                row()
                    .gap_2()
                    .child(
                        label(
                            match discussions {
                                Some(list) if unresolved > 0 => format!("Discussions ({} · {unresolved} unresolved)", list.len()),
                                Some(list) => format!("Discussions ({})", list.len()),
                                None => "Discussions".into(),
                            },
                            TEXT,
                        )
                        .text_size(crate::tpx(12.))
                        .flex_1(),
                    )
                    .child(
                        simple("lp-ctx-refresh-disc", "Refresh", cx, move |app| {
                            app.launchpad_mr_discussions.remove(&refresh_mr.launchpad_key());
                            app.select_launchpad_mr(refresh_mr.clone());
                        })
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(MUTED)),
                    ),
            )
            .when(loading, |col| col.child(label("Loading discussions…", MUTED).text_size(crate::tpx(11.5))))
            .when_some(error, |col, error| col.child(label(error, 0xf28b82).text_size(crate::tpx(11.5))))
            .when(discussions.is_some_and(Vec::is_empty), |col| {
                col.child(label(format!("No discussions on this {} yet.", mr.host.request()), MUTED).text_size(crate::tpx(11.5)))
            })
    }

    fn launchpad_mr_row(
        &self,
        mr: &GitLabMergeRequest,
        is_pinned: bool,
        is_snoozed: bool,
        cx: &Context<Self>,
    ) -> Div {
        let key = mr.launchpad_key();
        let pin_key = key.clone();
        let snooze_key = key.clone();
        let select_mr = mr.clone();
        let clone_mr = mr.clone();
        let open_mr = mr.clone();
        let web_url = mr.web_url.clone();
        let is_selected = self
            .launchpad_selected_mr
            .as_ref()
            .is_some_and(|sel| sel.launchpad_key() == key);
        let project = mr.project_path();
        let status = mr.status_label();
        let status_color = mr.launchpad_bucket(self.launchpad_username(mr.host)).accent();
        let updated = short_updated_date(&mr.updated_at).to_string();
        let snippet = mr
            .description
            .as_deref()
            .and_then(|d| d.lines().map(str::trim).find(|l| !l.is_empty()))
            .map(|l| l.to_string());
        let meta = format!(
            "{} · {} → {}{}{}",
            mr.author.display_name(),
            mr.source_branch,
            mr.target_branch,
            if mr.user_notes_count > 0 {
                format!(" · {}", crate::app::ai_merge_actions::count(mr.user_notes_count as usize, "comment"))
            } else {
                String::new()
            },
            if !updated.is_empty() {
                format!(" · {updated}")
            } else {
                String::new()
            }
        );

        // The actions move below the text when there is no space beside it.
        row()
            .flex_wrap()
            .px_3()
            .py_2()
            .gap_x_3()
            .gap_y_1()
            .rounded_sm()
            .bg(rgb(if is_selected { 0x252c38 } else { PANEL }))
            .border_1()
            .border_color(rgb(if is_selected { TEAL } else { BORDER }))
            .hover(|s| s.bg(rgb(0x262b35)))
            .child(
                column()
                    .id(SharedString::from(format!("lp-open:{key}")))
                    .debug_selector(|| "lp-card-text".into()) // Only used by tests.
                    .flex_1()
                    .min_w(crate::room(300.))
                    .gap_1()
                    .cursor_pointer()
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.select_launchpad_mr(select_mr.clone());
                        cx.notify();
                    }))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                label(
                                    format!("{project}{}", mr.number()),
                                    TEAL,
                                )
                                .text_size(crate::tpx(11.))
                                .flex_none(),
                            )
                            .child(
                                label(mr.title.clone(), TEXT)
                                    .text_size(crate::tpx(12.5))
                                    .flex_1()
                                    .truncate(),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .bg(rgb(BACKGROUND))
                                    .border_1()
                                    .border_color(rgb(status_color))
                                    .text_size(crate::tpx(10.5))
                                    .text_color(rgb(status_color))
                                    .child(status),
                            ),
                    )
                    .when_some(snippet, |c, line| {
                        c.child(
                            label(line, 0xb6bfd0)
                                .text_size(crate::tpx(11.))
                                .truncate(),
                        )
                    })
                    .child(
                        row()
                            .gap_2()
                            .child(
                                label(meta, MUTED)
                                    .text_size(crate::tpx(11.))
                                    .flex_1()
                                    .truncate(),
                            )
                            .children(mr.labels.iter().take(3).map(|lbl| {
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .bg(rgb(HEADER))
                                    .text_size(crate::tpx(10.))
                                    .text_color(rgb(MUTED))
                                    .child(lbl.clone())
                            })),
                    ),
            )
            .child(
                row()
                    .gap_1()
                    .flex_none()
                    .ml_auto()
                    .child(
                        simple(
                            SharedString::from(format!("lp-clone:{key}")),
                            "Clone this repo",
                            cx,
                            move |app| app.clone_launchpad_mr_repo(&clone_mr),
                        )
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(TEAL)),
                    )
                    .child(
                        simple(
                            SharedString::from(format!("lp-tab:{key}")),
                            "Tab",
                            cx,
                            move |app| {
                                app.open_gitlab_mr_in_project(open_mr.project_ref(), open_mr.clone());
                            },
                        )
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(MUTED)),
                    )
                    .child(
                        simple(
                            SharedString::from(format!("lp-pin:{key}")),
                            if is_pinned { "Unpin" } else { "Pin" },
                            cx,
                            move |app| app.toggle_launchpad_pin(pin_key.clone()),
                        )
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(if is_pinned { TEAL } else { MUTED })),
                    )
                    .child(
                        simple(
                            SharedString::from(format!("lp-snooze:{key}")),
                            if is_snoozed { "Unsnooze" } else { "Snooze" },
                            cx,
                            move |app| app.toggle_launchpad_snooze(snooze_key.clone()),
                        )
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(MUTED)),
                    )
                    .when(!web_url.is_empty(), |actions| {
                        actions.child(
                            simple(
                                SharedString::from(format!("lp-web:{key}")),
                                "Browser",
                                cx,
                                move |app| {
                                    if let Err(err) = gitlab::open_web_url(&web_url) {
                                        app.notice = err;
                                        app.error = true;
                                    }
                                },
                            )
                            .text_size(crate::tpx(11.))
                            .text_color(rgb(MUTED)),
                        )
                    }),
            )
    }

    fn launchpad_issue_row(
        &self,
        issue: &GitLabIssue,
        is_pinned: bool,
        is_snoozed: bool,
        cx: &Context<Self>,
    ) -> Div {
        let key = issue.launchpad_key();
        let pin_key = key.clone();
        let snooze_key = key.clone();
        let open_issue = issue.clone();
        let web_url = issue.web_url.clone();
        let project = issue.project_path();
        let updated = short_updated_date(&issue.updated_at).to_string();
        let milestone = issue
            .milestone
            .as_ref()
            .map(|m| m.title.as_str())
            .filter(|s| !s.is_empty());
        let meta = format!(
            "by {}{}{}{}",
            issue.author.display_name(),
            milestone.map(|m| format!(" · {m}")).unwrap_or_default(),
            if issue.user_notes_count > 0 {
                format!(" · {}", crate::app::ai_merge_actions::count(issue.user_notes_count as usize, "comment"))
            } else {
                String::new()
            },
            if !updated.is_empty() {
                format!(" · {updated}")
            } else {
                String::new()
            }
        );

        // The actions move below the text when there is no space beside it.
        row()
            .flex_wrap()
            .px_3()
            .py_2()
            .gap_x_3()
            .gap_y_1()
            .rounded_sm()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .hover(|s| s.bg(rgb(0x262b35)))
            .child(
                column()
                    .id(SharedString::from(format!("lp-open:{key}")))
                    .flex_1()
                    .min_w(crate::room(300.))
                    .gap_1()
                    .cursor_pointer()
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.open_gitlab_issue_in_project(open_issue.project_ref(), open_issue.clone());
                        cx.notify();
                    }))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                label(
                                    if project.is_empty() {
                                        format!("#{}", issue.iid)
                                    } else {
                                        format!("{project}#{}", issue.iid)
                                    },
                                    GREEN,
                                )
                                .text_size(crate::tpx(11.))
                                .flex_none(),
                            )
                            .child(
                                label(issue.title.clone(), TEXT)
                                    .text_size(crate::tpx(12.5))
                                    .flex_1()
                                    .truncate(),
                            ),
                    )
                    .child(
                        row()
                            .gap_2()
                            .child(
                                label(meta, MUTED)
                                    .text_size(crate::tpx(11.))
                                    .flex_1()
                                    .truncate(),
                            )
                            .children(issue.labels.iter().take(3).map(|lbl| {
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .bg(rgb(HEADER))
                                    .text_size(crate::tpx(10.))
                                    .text_color(rgb(MUTED))
                                    .child(lbl.clone())
                            })),
                    ),
            )
            .child(
                row()
                    .gap_1()
                    .flex_none()
                    .ml_auto()
                    .child(
                        simple(
                            SharedString::from(format!("lp-pin:{key}")),
                            if is_pinned { "Unpin" } else { "Pin" },
                            cx,
                            move |app| app.toggle_launchpad_pin(pin_key.clone()),
                        )
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(if is_pinned { TEAL } else { MUTED })),
                    )
                    .child(
                        simple(
                            SharedString::from(format!("lp-snooze:{key}")),
                            if is_snoozed { "Unsnooze" } else { "Snooze" },
                            cx,
                            move |app| app.toggle_launchpad_snooze(snooze_key.clone()),
                        )
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(MUTED)),
                    )
                    .when(!web_url.is_empty(), |actions| {
                        actions.child(
                            simple(
                                SharedString::from(format!("lp-web:{key}")),
                                "Browser",
                                cx,
                                move |app| {
                                    if let Err(err) = gitlab::open_web_url(&web_url) {
                                        app.notice = err;
                                        app.error = true;
                                    }
                                },
                            )
                            .text_size(crate::tpx(11.))
                            .text_color(rgb(MUTED)),
                        )
                    }),
            )
    }
}

type DrawRow = Box<dyn Fn(&App, &Context<App>) -> gpui::AnyElement>;

/// The rows of Launchpad. Each is only drawn when it is on screen.
#[derive(Default)]
struct Rows(Vec<DrawRow>);

impl Rows {
    /// Something with space above it, like the start of a group.
    fn block(&mut self, draw: impl Fn() -> Div + 'static) {
        self.0.push(Box::new(move |_, _| column().w_full().px_4().pt_4().child(draw()).into_any_element()));
    }

    fn header(&mut self, title: &str, count: usize, accent: u32) {
        let title = title.to_owned();
        self.block(move || launchpad_group_header(&title, count, accent));
    }

    fn empty(&mut self, title: &str, description: &str) {
        let (title, description) = (title.to_owned(), description.to_owned());
        self.block(move || launchpad_empty_card(&title, &description));
    }

    fn item(&mut self, draw: impl Fn(&App, &Context<App>) -> gpui::AnyElement + 'static) {
        let index = self.0.len();
        self.0.push(Box::new(move |app, cx| {
            column().w_full().px_4().pt_1p5().debug_selector(move || format!("launchpad-{index}")).child(draw(app, cx)).into_any_element()
        }));
    }

    fn request(&mut self, at: usize, pinned: bool, snoozed: bool) {
        self.item(move |app, cx| match app.launchpad_data.as_ref().and_then(|data| data.merge_requests.get(at)) {
            Some(mr) => app.launchpad_mr_row(mr, pinned, snoozed, cx).into_any_element(),
            None => gpui::Empty.into_any_element(),
        });
    }

    fn issue(&mut self, at: usize, pinned: bool, snoozed: bool) {
        self.item(move |app, cx| match app.launchpad_data.as_ref().and_then(|data| data.issues.get(at)) {
            Some(issue) => app.launchpad_issue_row(issue, pinned, snoozed, cx).into_any_element(),
            None => gpui::Empty.into_any_element(),
        });
    }
}

/// The index of an item that is borrowed from this slice.
fn place<T>(all: &[T], item: &T) -> usize {
    (item as *const T as usize - all.as_ptr() as usize) / std::mem::size_of::<T>()
}

fn wip_row(idx: usize, path: &str, branch: &str, count: usize, cx: &Context<App>) -> gpui::Stateful<Div> {
    let open_path = path.to_owned();
    let repo_name = git::name(path);
    row()
        .id(("lp-wip", idx))
        .px_3()
        .py_2()
        .gap_3()
        .rounded_sm()
        .bg(rgb(PANEL))
        .border_1()
        .border_color(rgb(BORDER))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x272c36)))
        .on_click(cx.listener(move |app, _, _, cx| {
            app.tab = "Graph".into();
            app.open(open_path.clone());
            cx.notify();
        }))
        .child(
            label(repo_name, TEXT)
                .text_size(crate::tpx(12.5))
                .flex_1(),
        )
        .child(
            label(branch.to_owned(), TEAL).text_size(crate::tpx(11.5)),
        )
        .child(
            label(
                format!("{count} changed file{}", if count == 1 { "" } else { "s" }),
                0xf0b866,
            )
            .text_size(crate::tpx(11.5)),
        )
}

fn launchpad_group_header(title: &str, count: usize, accent: u32) -> Div {
    row()
        .gap_2()
        .pb_1()
        .child(div().size(px(8.)).rounded_full().bg(rgb(accent)))
        .child(label(title.to_string(), TEXT).text_size(crate::tpx(12.5)))
        .child(label(format!("({count})"), MUTED).text_size(crate::tpx(11.5)))
}

fn launchpad_empty_card(title: &str, description: &str) -> Div {
    column()
        .p_5()
        .gap_1p5()
        .rounded_md()
        .bg(rgb(PANEL))
        .border_1()
        .border_color(rgb(BORDER))
        .max_w(px(500.))
        .child(label(title.to_string(), TEXT).text_size(crate::tpx(13.5)))
        .child(label(description.to_string(), MUTED).text_size(crate::tpx(12.)))
}

fn request_context(mr: &GitLabMergeRequest) -> Div {
    column()
        .p_2p5()
        .gap_1()
        .rounded_sm()
        .bg(rgb(BACKGROUND))
        .border_1()
        .border_color(rgb(BORDER))
        .child(label("Context", MUTED).text_size(crate::tpx(11.)))
        .child(match mr.description.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
            Some(text) => review::render_markdown(text).into_any_element(),
            None => label("No description provided.", MUTED).text_size(crate::tpx(12.)).into_any_element(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launchpad_filters_match_people_and_text() {
        let mr: GitLabMergeRequest = serde_json::from_str(
            r#"{"id":1,"iid":42,"title":"Fix Login","web_url":"https://h/team/web/-/merge_requests/42","state":"opened",
                "source_branch":"fix/login","target_branch":"main","author":{"username":"ann","name":"Ann Ölund"},
                "assignees":[{"username":"bob","name":"Bob"}],"reviewers":[{"username":"cy","name":"Cy"}],"labels":["Urgent"]}"#,
        )
        .unwrap();
        for (user, involvement, expected) in [
            ("ann", "Created by Me", true), ("@Ann", "Created by Me", true), ("bob", "Created by Me", false), ("", "Created by Me", false),
            ("bob", "Assigned to Me", true), ("cy", "Assigned to Me", false), ("cy", "Needs my review", true), ("ann", "Needs my review", false),
            ("nobody", "Mine", true),
        ] {
            assert_eq!(mr_matches_filters(&mr, user, involvement, ""), expected, "{user} {involvement}");
        }
        // The search box passes lowercase text.
        for query in ["login", "!42", "fix/login", "main", "ölund", "urgent", "team/web"] {
            assert!(mr_matches_filters(&mr, "ann", "Mine", query), "{query}");
        }
        assert!(!mr_matches_filters(&mr, "ann", "Mine", "logout"));
        assert!(!mr_matches_filters(&mr, "bob", "Created by Me", "login"), "both filters must match");

        let issue: GitLabIssue = serde_json::from_str(
            r#"{"id":1,"iid":7,"title":"Crash","web_url":"https://h/team/web/-/issues/7","state":"opened",
                "author":{"username":"ann","name":"Ann"},"assignees":[{"username":"bob","name":"Bob"}],"labels":["Bug"]}"#,
        )
        .unwrap();
        assert!(issue_matches_filters(&issue, "bob", "Assigned to Me", "#7"));
        assert!(issue_matches_filters(&issue, "ann", "Created by Me", "bug"));
        assert!(!issue_matches_filters(&issue, "ann", "Assigned to Me", ""));
        assert!(!issue_matches_filters(&issue, "ann", "Needs my review", ""), "issues have no reviewers");
    }
}
