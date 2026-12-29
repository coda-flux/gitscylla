use super::*;

/// The name of a setting that takes several lines. It is level with the first control, which has this height.
fn first_line_label(text: &'static str, control_height: f32) -> Div {
    row()
        .debug_selector(move || format!("setting-{text}"))
        .w(px(220.))
        .flex_shrink_0()
        .min_h(crate::room(control_height))
        .child(label(text, TEXT).min_w_0())
}

impl App {
    fn integration_page(&self, cx: &Context<Self>) -> Div {
        let host = self.integration_host;
        let name = host.name();
        let account = self.account(host);
        let gl = self.session.preferences.host(host);
        let (url_field, token_field) = match host {
            GitHost::GitLab => (Field::GitLabServerUrl, Field::GitLabToken),
            GitHost::GitHub => (Field::GitHubServerUrl, Field::GitHubToken),
        };
        let connected_label = match (&gl.connected_name, &gl.connected_username) {
            (Some(name), Some(user)) if !name.trim().is_empty() => {
                Some(format!("{name} (@{user})"))
            }
            (_, Some(user)) => Some(format!("@{user}")),
            _ => None,
        };
        column()
            .w_full()
            .max_w(px(760.))
            .min_w_0()
            .gap_4()
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .child(label("Integrations", TEXT).text_size(crate::tpx(20.)))
                    .child(
                        label("READ-ONLY", 0xd8f5dc)
                            .bg(rgb(0x284b3a))
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .text_size(crate::tpx(10.)),
                    ),
            )
            .child(row().gap_1p5().children(GitHost::ALL.into_iter().map(|tab| {
                let connected = self.session.preferences.host(tab).enabled;
                outlined(
                    simple(gpui::SharedString::from(format!("pref-host:{}", tab.name())), tab.name(), cx, move |app| {
                        app.integration_host = tab;
                        app.load_account_status(tab);
                    })
                    .gap_1p5()
                    .text_size(crate::tpx(12.))
                    .when(connected, |tab| tab.child(label("✓", GREEN))),
                    tab == host,
                )
            })))
            .child(
                column()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(0x2e5e4e))
                    .gap_1()
                    .child(label("Read-Only & Keychain Safety", GREEN).text_size(crate::tpx(13.)))
                    .child(
                        label(
                            match host {
                                GitHost::GitLab => "GitLab integration is strictly read-only (HTTP GET only). Your Personal Access Token only needs the read_api scope and is stored in the macOS Keychain—never saved in plain text. No GitLab requests run unless you enable and connect an account.",
                                GitHost::GitHub => "GitHub integration is strictly read-only: it only asks for data and never changes anything. Your token is stored in the macOS Keychain—never saved in plain text. No GitHub requests run unless you enable and connect an account.",
                            },
                            MUTED,
                        )
                        .text_size(crate::tpx(12.)),
                    ),
            )
            .child(checkbox(
                "pref-host-enabled",
                gl.enabled,
                if host == GitHost::GitHub { "Enable read-only GitHub repository detection" } else { "Enable read-only GitLab project detection" },
                cx,
                move |app| app.toggle_host(host),
            ))
            .child(
                column()
                    .gap_1()
                    .child(label(format!("{name} Server URL"), MUTED).text_size(crate::tpx(12.)))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                self.input(
                                    url_field,
                                    host.default_server_url(),
                                    &gl.server_url,
                                    cx,
                                )
                                .w(px(380.)),
                            )
                            .child(outlined(
                                simple(
                                    "pref-host-reset-url",
                                    if host == GitHost::GitHub { "Use github.com" } else { "Use gitlab.com" },
                                    cx,
                                    move |app| {
                                        app.session.preferences.host_mut(host).server_url =
                                            host.default_server_url().into();
                                        app.load_account_status(host);
                                        app.account_mut(host).test_status = None;
                                    },
                                )
                                .text_size(crate::tpx(11.)),
                                false,
                            )),
                    )
                    .child(
                        label(
                            match host {
                                GitHost::GitLab => "Supports https://gitlab.com or any self-hosted GitLab server URL (http:// or https://).",
                                GitHost::GitHub => "Supports https://github.com, *.ghe.com, or a GitHub Enterprise Server URL.",
                            },
                            MUTED,
                        )
                        .text_size(crate::tpx(11.)),
                    ),
            )
            .child(
                column()
                    .gap_1()
                    .child(
                        row()
                            .gap_2()
                            .items_center()
                            .child(
                                label(
                                    match host {
                                        GitHost::GitLab => "Personal Access Token (read_api scope)",
                                        GitHost::GitHub => "Personal Access Token",
                                    },
                                    MUTED,
                                )
                                .text_size(crate::tpx(12.)),
                            )
                            .when(account.has_saved_token, |r| {
                                r.child(
                                    label("✓ Saved in macOS Keychain", GREEN)
                                        .text_size(crate::tpx(11.)),
                                )
                            }),
                    )
                    .child(
                        row()
                            .gap_2()
                            .child(
                                self.input_field(
                                    token_field,
                                    if account.has_saved_token {
                                        "Saved in Keychain — enter new token to replace"
                                    } else {
                                        if host == GitHost::GitHub { "github_pat_… or ghp_…" } else { "glpat-…" }
                                    },
                                    &account.token_input,
                                    !account.show_token,
                                    false,
                                    cx,
                                )
                                .w(px(380.)),
                            )
                            .child(outlined(
                                simple(
                                    "pref-host-show-token",
                                    if account.show_token { "Hide" } else { "Show" },
                                    cx,
                                    move |app| {
                                        let account = app.account_mut(host);
                                        account.show_token = !account.show_token;
                                    },
                                )
                                .text_size(crate::tpx(11.)),
                                false,
                            )),
                    ),
            )
            .when(host == GitHost::GitHub, |col| {
                col.child(
                    column()
                        .gap_1()
                        .child(
                            label(
                                "Use a fine-grained token with read-only access to Actions, Commit statuses, Contents, Issues and Pull requests, or a classic token with the `repo` scope. An organization may have to approve the token first.",
                                MUTED,
                            )
                            .text_size(crate::tpx(11.)),
                        )
                        .child(row().child(outlined(
                            simple("pref-host-new-token", "Create a Token on GitHub…", cx, |app| {
                                let server = &app.session.preferences.github.server_url;
                                let opened = GitHost::GitHub
                                    .normalize_server_url(server)
                                    .and_then(|url| gitlab::open_web_url(&format!("{url}/settings/personal-access-tokens/new")));
                                if let Err(error) = opened {
                                    app.notice = error;
                                    app.error = true;
                                }
                            })
                            .text_size(crate::tpx(11.)),
                            false,
                        ))),
                )
            })
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(outlined(
                        simple("pref-host-save-token", "Save", cx, move |app| {
                            app.save_host_token(host);
                        }),
                        true,
                    ))
                    .child(outlined(
                        button(
                            "pref-host-test",
                            if account.testing {
                                "Testing…"
                            } else {
                                "Test Connection"
                            },
                            cx,
                            move |app, _, cx| {
                                app.test_host_connection(host, cx);
                            },
                        ),
                        false,
                    ))
                    .when(account.has_saved_token || gl.connected_username.is_some(), |r| {
                        r.child(outlined(
                            simple("pref-host-disconnect", "Disconnect & Clear Token", cx, move |app| {
                                app.clear_host_token(host);
                            })
                            .text_color(rgb(0xe88b8b)),
                            false,
                        ))
                    }),
            )
            .when_some(connected_label, |col, who| {
                col.child(
                    row()
                        .gap_2()
                        .items_center()
                        .child(label("Connected Account:", MUTED).text_size(crate::tpx(12.)))
                        .child(label(who, GREEN).text_size(crate::tpx(12.))),
                )
            })
            .when_some(account.test_status.as_ref(), |col, (ok, msg)| {
                col.child(
                    label(msg.clone(), if *ok { GREEN } else { 0xe88b8b })
                        .text_size(crate::tpx(12.)),
                )
            })
            .child(
                column()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .gap_2p5()
                    .child(
                        label("Auto-Refresh Polling Intervals (Read-Only)", TEXT)
                            .text_size(crate::tpx(13.)),
                    )
                    .child(
                        label(
                            format!("Choose how often to check {name} for updates while a {name} repository is open. Set to Off to disable periodic checks."),
                            MUTED,
                        )
                        .text_size(crate::tpx(11.5)),
                    )
                    .child(
                        row()
                            .gap_3()
                            .items_center()
                            .child(label(if host == GitHost::GitHub { "Actions & Jobs" } else { "Pipelines & Jobs" }, TEXT).w(px(120.)).text_size(crate::tpx(12.)))
                            .child(row().gap_1p5().flex_wrap().children(
                                [(0u64, "Off"), (15, "15s"), (30, "30s"), (60, "1m"), (300, "5m")]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (secs, text))| {
                                        outlined(
                                            simple(
                                                ("gl-poll-pipe", i),
                                                text,
                                                cx,
                                                move |app| {
                                                    app.session
                                                        .preferences
                                                        .host_mut(host)
                                                        .pipeline_poll_secs = secs;
                                                    app.session
                                                        .preferences
                                                        .host_mut(host)
                                                        .pipeline_poll_configured = true;
                                                    app.gitlab_last_pipeline_poll =
                                                        std::time::Instant::now();
                                                    app.gitlab_last_jobs_poll =
                                                        app.gitlab_last_pipeline_poll;
                                                    app.save();
                                                },
                                            )
                                            .text_size(crate::tpx(11.)),
                                            gl.effective_pipeline_poll_secs(false) == secs,
                                        )
                                    }),
                            )),
                    )
                    .child(
                        row()
                            .gap_3()
                            .items_center()
                            .child(
                                label(format!("{}s", host.request_title()), TEXT)
                                    .w(px(120.))
                                    .text_size(crate::tpx(12.)),
                            )
                            .child(row().gap_1p5().flex_wrap().children(
                                [(0u64, "Off"), (30, "30s"), (60, "1m"), (120, "2m"), (300, "5m")]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (secs, text))| {
                                        outlined(
                                            simple(
                                                ("gl-poll-mr", i),
                                                text,
                                                cx,
                                                move |app| {
                                                    app.session
                                                        .preferences
                                                        .host_mut(host)
                                                        .mr_poll_secs = secs;
                                                    app.gitlab_last_mr_poll =
                                                        std::time::Instant::now();
                                                    app.save();
                                                },
                                            )
                                            .text_size(crate::tpx(11.)),
                                            gl.mr_poll_secs == secs,
                                        )
                                    }),
                            )),
                    )
                    .child(
                        row()
                            .gap_3()
                            .items_center()
                            .child(label("Issues", TEXT).w(px(120.)).text_size(crate::tpx(12.)))
                            .child(row().gap_1p5().flex_wrap().children(
                                [(0u64, "Off"), (60, "1m"), (120, "2m"), (300, "5m"), (600, "10m")]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, (secs, text))| {
                                        outlined(
                                            simple(
                                                ("gl-poll-issue", i),
                                                text,
                                                cx,
                                                move |app| {
                                                    app.session
                                                        .preferences
                                                        .host_mut(host)
                                                        .issue_poll_secs = secs;
                                                    app.gitlab_last_issue_poll =
                                                        std::time::Instant::now();
                                                    app.save();
                                                },
                                            )
                                            .text_size(crate::tpx(11.)),
                                            gl.issue_poll_secs == secs,
                                        )
                                    }),
                            )),
                    ),
            )
            .child(
                column()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .gap_2()
                    .child(
                        row()
                            .justify_between()
                            .items_center()
                            .child(label("Current Repository Detection", TEXT).text_size(crate::tpx(13.)))
                            .child(outlined(
                                simple(
                                    "pref-host-refresh",
                                    if matches!(
                                        self.gitlab_repo_state,
                                        gitlab::GitLabRepoState::Detecting(_)
                                    ) {
                                        "Refreshing…"
                                    } else {
                                        "Refresh"
                                    },
                                    cx,
                                    |app| {
                                        app.detect_gitlab_project(true);
                                    },
                                )
                                .text_size(crate::tpx(11.)),
                                false,
                            )),
                    )
                    .child(match &self.gitlab_repo_state {
                        _ if self.repo_host().is_some_and(|other| other != host) => label(
                            format!("This repository belongs to {}.", self.repo_host().unwrap_or_default().name()),
                            MUTED,
                        )
                        .text_size(crate::tpx(12.))
                        .into_any_element(),
                        gitlab::GitLabRepoState::NotConfigured => label(
                            if self.real() {
                                format!("Connect a {name} account above to see its requests, issues and CI for the repositories you open.")
                            } else {
                                format!("Open a local repository to detect its {name} {}.", host.project())
                            },
                            MUTED,
                        )
                        .text_size(crate::tpx(12.))
                        .into_any_element(),
                        gitlab::GitLabRepoState::NoMatchingRemote => {
                            let repo_label = std::path::Path::new(&self.repo.root)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or(&self.repo.root);
                            label(
                                format!("No remote in {repo_label} matches {}.", gl.server_url),
                                MUTED,
                            )
                            .text_size(crate::tpx(12.))
                            .into_any_element()
                        }
                        gitlab::GitLabRepoState::Detecting(remote) => label(
                            format!(
                                "Checking {} ({})…",
                                remote.project_path, remote.remote_name
                            ),
                            TEAL,
                        )
                        .text_size(crate::tpx(12.))
                        .into_any_element(),
                        gitlab::GitLabRepoState::Connected { remote, project } => {
                            let web_url = project.web_url.clone();
                            let mut details = vec![
                                format!("Remote: {}", remote.remote_name),
                                format!("Visibility: {}", project.visibility),
                            ];
                            if let Some(branch) = &project.default_branch {
                                details.push(format!("Default branch: {branch}"));
                            }
                            if let Some(issues) = project.open_issues_count {
                                details.push(format!("Open issues: {issues}"));
                            }
                            column()
                                .gap_1()
                                .child(
                                    row()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            label(
                                                format!("✓ {}", project.path_with_namespace),
                                                GREEN,
                                            )
                                            .text_size(crate::tpx(12.)),
                                        )
                                        .when(!web_url.is_empty(), |r| {
                                            r.child(outlined(
                                                simple(
                                                    "pref-host-open-web",
                                                    "Open in Browser",
                                                    cx,
                                                    move |app| {
                                                        match gitlab::open_web_url(&web_url) {
                                                            Ok(()) => {
                                                                app.notice = format!("Opened {} in browser", host.project());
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
                                    label(details.join(" · "), MUTED).text_size(crate::tpx(11.)),
                                )
                                .into_any_element()
                        }
                        gitlab::GitLabRepoState::Error { remote, message } => column()
                            .gap_1()
                            .child(
                                label(
                                    format!(
                                        "Matched remote {} ({}), but lookup failed:",
                                        remote.remote_name, remote.project_path
                                    ),
                                    0xe0b25c,
                                )
                                .text_size(crate::tpx(12.)),
                            )
                            .child(label(message.clone(), 0xe88b8b).text_size(crate::tpx(11.)))
                            .into_any_element(),
                    }),
            )
    }

    pub(crate) fn preferences_view(&self, cx: &Context<Self>) -> Div {
        let categories = [
            ("General", "icons/settings.svg"),
            ("Profiles", "icons/user.svg"),
            ("Integrations", "icons/cloud.svg"),
            ("SSH", "icons/key.svg"),
            ("AI", "icons/launchpad.svg"),
            ("External Tools", "icons/wrench.svg"),
            ("UI Customization", "icons/palette.svg"),
            ("Commit Signing", "icons/shield.svg"),
            ("Editor", "icons/code.svg"),
            ("In-App Terminal", "icons/terminal.svg"),
        ];
        let prefs = &self.session.preferences;
        let left = column()
            // Wide enough for the longest name at every zoom.
            .w(px(self.session.preferences.prefs_sidebar_width.clamp(170., 360.).max(crate::grow(170.))))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .p_3()
            .gap_2()
            .child(
                simple("exit-prefs", "", cx, |app| {
                    let branch = app.session.preferences.default_branch_name.trim().to_string();
                    app.session.preferences.default_branch_name =
                        if branch.is_empty() { "main".into() } else { branch };
                    let shell = app.session.preferences.terminal_shell.trim().to_string();
                    app.session.preferences.terminal_shell = if shell.is_empty() {
                        crate::platform::default_shell()
                    } else {
                        shell
                    };
                    app.prefs_initial_commits_text =
                        app.session.preferences.initial_commits.to_string();
                    app.settings = false;
                    app.editing = None;
                    app.save();
                })
                .gap_1p5()
                .text_size(crate::tpx(14.))
                .h(crate::room(32.))
                .child(icons::icon("icons/chevron-left.svg", 14., TEXT))
                .child(label("Exit Preferences", TEXT)),
            )
            .child(
                column()
                    .pt_2()
                    .gap_1()
                    .child(label("Preferences", MUTED).text_size(crate::tpx(11.)).px_2())
                    .children(categories.into_iter().enumerate().map(|(idx, (cat, icon_path))| {
                        let active = self.prefs_section == cat;
                        simple(("pref-cat", idx), "", cx, move |app| {
                            app.prefs_section = cat;
                            if cat == "Integrations" {
                                app.load_account_status(app.integration_host);
                            }
                        })
                        .h(crate::room(32.))
                        .gap_2()
                        .bg(rgb(if active { SELECTED } else { PANEL }))
                        .child(icons::icon(
                            icon_path,
                            14.,
                            if active { TEAL } else { MUTED },
                        ))
                        .child(label(cat, if active { TEXT } else { MUTED }))
                    })),
            );

        let content = match self.prefs_section {
            "Integrations" => self.integration_page(cx),
            "Profiles" => column()
                .gap_4()
                .child(label("Profiles & Git Identity", TEXT).text_size(crate::tpx(20.)))
                .child(
                    column()
                        .p_3()
                        .rounded_md()
                        .bg(rgb(PANEL))
                        .border_1()
                        .border_color(rgb(0x2e5e4e))
                        .gap_1()
                        .child(label("Privacy Guarantee", GREEN).text_size(crate::tpx(13.)))
                        .child(
                            label(
                                "No usage tracking or crash uploads. Settings stay on this device. Connected GitLab and GitHub accounts can refresh automatically. AI requests send selected context to your chosen provider.",
                                MUTED,
                            )
                            .text_size(crate::tpx(12.)),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Repository Author Name", TEXT).w(px(200.)).flex_shrink_0())
                        .child(
                            self.input(Field::Name, "Name", &self.identity_name, cx)
                                .w(px(280.)),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Repository Author Email", TEXT).w(px(200.)).flex_shrink_0())
                        .child(
                            self.input(Field::Email, "Email", &self.identity_email, cx)
                                .w(px(280.)),
                        ),
                )
                .child(
                    row().pl(px(216.)).child(outlined(
                        simple("save-author-prefs", "Save for this repository", cx, |app| {
                            if !app.real() {
                                app.notice = "Open a repository to save its author".into();
                                app.error = true;
                                return;
                            }
                            let name = app.identity_name.trim().to_string();
                            let email = app.identity_email.trim().to_string();
                            match git::edit_local_config_atomically(&app.repo.root, || {
                                Ok(vec![
                                    if name.is_empty() {
                                        ["--unset-all", "user.name", ""]
                                    } else {
                                        ["--replace-all", "user.name", name.as_str()]
                                    },
                                    if email.is_empty() {
                                        ["--unset-all", "user.email", ""]
                                    } else {
                                        ["--replace-all", "user.email", email.as_str()]
                                    },
                                ])
                            }) {
                                Ok(_) => {
                                    app.notice = "Author saved for this repository".into();
                                    app.error = false;
                                }
                                Err(error) => {
                                    app.notice = error;
                                    app.error = true;
                                }
                            }
                        }),
                        true,
                    )),
                ),
            "UI Customization" => column()
                .gap_4()
                .child(label("UI Customization", TEXT).text_size(crate::tpx(20.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("Fonts & Sizes", TEXT).w(px(220.)).flex_shrink_0())
                        .child(outlined(
                            simple("pref-fonts-sizes", "Adjust Fonts & Sizes…", cx, |app| app.ui_tuner_open = true),
                            false,
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .items_start()
                        .child(first_line_label("Default Pull Action", 24.))
                        .child(row().gap_2().flex_wrap().flex_1().min_w_0().children(
                            PullMode::ALL.into_iter().enumerate().map(|(i, mode)| {
                                outlined(
                                    simple(("pref-pull", i), mode.label(), cx, move |app| {
                                        app.session.pull_mode = mode;
                                        app.save();
                                    }),
                                    self.session.pull_mode == mode,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Default Diff Layout", TEXT).w(px(220.)).flex_shrink_0())
                        .child(row().gap_2().children(
                            [
                                (DiffLayout::Split, "Split"),
                                (DiffLayout::Inline, "Inline"),
                                (DiffLayout::Hunks, "Hunks"),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(idx, (layout, name))| {
                                outlined(
                                    simple(("pref-diff", idx), name, cx, move |app| {
                                        app.session.diff_layout = layout;
                                        app.reload_current_diff();
                                        app.save();
                                    }),
                                    self.session.diff_layout == layout,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Ignore Whitespace in Diffs", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-ignore-ws",
                            self.session.ignore_whitespace,
                            "Ignore whitespace changes",
                            cx,
                            |app| {
                                app.session.ignore_whitespace = !app.session.ignore_whitespace;
                                app.comparison_data = None;
                                app.comparison_hunk = None;
                                app.whitespace_diff = app
                                    .session
                                    .ignore_whitespace
                                    .then(|| app.load_whitespace_diff());
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Repository Management", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-wip-sum",
                            prefs.show_wip_summary,
                            "Show WIP summary badges",
                            cx,
                            |app| {
                                app.session.preferences.show_wip_summary =
                                    !app.session.preferences.show_wip_summary;
                                app.save();
                            },
                        )),
                ),
            "AI" => {
                let is_agent = prefs.ai.provider.is_agent();
                let env_hint = {
                    let vars = prefs.ai.provider.env_key_names();
                    if vars.is_empty() {
                        "API Key (optional for local endpoints)".to_string()
                    } else {
                        format!(
                            "{} API Key (optional if {} is set in environment)",
                            prefs.ai.provider.label(),
                            vars.join(" or ")
                        )
                    }
                };
                let cli_cmd_display = prefs.ai.resolved_agent_command();
                let cli_found = is_agent && ai::find_cli_in_path(&cli_cmd_display).is_some();
                column()
                .w_full()
                .max_w(px(760.))
                .min_w_0()
                .gap_4()
                .child(label("AI", TEXT).text_size(crate::tpx(20.)))
                .child(
                    label(
                        "Connect OpenAI, Anthropic, Google Gemini, OpenRouter, local Ollama/LM Studio, or your installed CLI coding agents (Claude Code, Codex CLI, Antigravity). Requests only run when you explicitly click an AI button.",
                        MUTED,
                    )
                    .text_size(crate::tpx(12.)),
                )
                .child(checkbox(
                    "pref-ai-enabled",
                    prefs.ai.enabled,
                    "Enable AI features",
                    cx,
                    |app| {
                        app.session.preferences.ai.enabled = !app.session.preferences.ai.enabled;
                        app.save();
                    },
                ))
                .when(is_agent, |content| {
                    content.child(
                        column()
                            .gap_1()
                            .child(checkbox(
                                "pref-ai-allow-agent-reviews",
                                prefs.ai.allow_agent_reviews,
                                "Allow coding agents for AI reviews",
                                cx,
                                |app| {
                                    let ai = &mut app.session.preferences.ai;
                                    ai.allow_agent_reviews = !ai.allow_agent_reviews;
                                    app.save();
                                },
                            ))
                            .child(
                                label("For every AI action, Claude Code, Codex and Antigravity can read files but not change them, and run without your MCP servers or web access. A custom command has the permissions you give it.", MUTED)
                                    .text_size(crate::tpx(11.)),
                            ),
                    )
                })
                .child(
                    column()
                        .gap_1p5()
                        .child(label("API Providers", MUTED).text_size(crate::tpx(12.)))
                        .child(row().gap_1p5().flex_wrap().children(
                            ai::AiProvider::API_PROVIDERS.into_iter().enumerate().map(|(i, p)| {
                                outlined(
                                    button(("ai-prov-api", i), p.label(), cx, move |app, _, cx| app.choose_ai_provider(p, cx))
                                    .text_size(crate::tpx(12.)),
                                    prefs.ai.provider == p,
                                )
                            }),
                        ))
                        .child(label("Local Coding Agents (CLI)", MUTED).text_size(crate::tpx(12.)).pt_1())
                        .child(row().gap_1p5().flex_wrap().children(
                            ai::AiProvider::AGENT_PROVIDERS.into_iter().enumerate().map(|(i, p)| {
                                let installed = p == ai::AiProvider::CustomAgent
                                    || ai::find_cli_in_path(p.default_agent_command()).is_some();
                                let selected = prefs.ai.provider == p;
                                if installed {
                                    let btn_label = if p == ai::AiProvider::CustomAgent {
                                        p.label().to_string()
                                    } else {
                                        format!("✓ {}", p.label())
                                    };
                                    outlined(
                                        button(("ai-prov-agent", i), btn_label, cx, move |app, _, cx| app.choose_ai_provider(p, cx))
                                        .text_size(crate::tpx(12.)),
                                        selected,
                                    )
                                    .into_any_element()
                                } else {
                                    gpui::div()
                                        .id(("ai-prov-agent-disabled", i))
                                        .px_2p5()
                                        .min_h(crate::room(28.))
                                        .flex()
                                        .items_center()
                                        .rounded_sm()
                                        .bg(rgb(0x1f232b))
                                        .border_1()
                                        .border_color(rgb(0x2a2f3a))
                                        .text_size(crate::tpx(12.))
                                        .text_color(rgb(0x868e9c))
                                        .child(format!("{} (not installed)", p.label()))
                                        .into_any_element()
                                }
                            }),
                        )),
                )
                .when(!is_agent, |col| {
                    col.child(
                        column()
                            .gap_1()
                            .child(label("Endpoint URL", MUTED).text_size(crate::tpx(12.)))
                            .child(
                                self.input(
                                    Field::AiEndpoint,
                                    prefs.ai.provider.default_endpoint(),
                                    &prefs.ai.endpoint,
                                    cx,
                                )
                                .w(px(460.)),
                            ),
                    )
                    .child({
                        column()
                            .gap_1p5()
                            .child(label("Model", MUTED).text_size(crate::tpx(12.)))
                            .child(
                                row()
                                    .gap_2()
                                    .child(
                                        self.input(
                                            Field::AiModel,
                                            "Choose a model from the list, or type its name",
                                            &prefs.ai.model,
                                            cx,
                                        )
                                        .w(px(340.)),
                                    )
                                    .child(outlined(
                                        button(
                                            "pref-ai-fetch-models",
                                            if self.ai_fetching_models {
                                                "Fetching…"
                                            } else {
                                                "Fetch Models"
                                            },
                                            cx,
                                            |app, _, cx| app.fetch_ai_models(cx),
                                        )
                                        .text_size(crate::tpx(11.5)),
                                        false,
                                    )),
                            )
                            .child(self.ai_model_list("ai-api-models-box", format!("from {}", prefs.ai.provider.label()), cx))
                    })
                    .child(
                        column()
                            .gap_1()
                            .child(label(env_hint, MUTED).text_size(crate::tpx(12.)))
                            .child(
                                row()
                                    .gap_2()
                                    .child(
                                        self.input_field(
                                            Field::AiApiKey,
                                            "sk-…",
                                            &prefs.ai.api_key,
                                            !self.ai_show_key,
                                            false,
                                            cx,
                                        )
                                        .w(px(380.)),
                                    )
                                    .child(outlined(
                                        simple(
                                            "pref-ai-show-key",
                                            if self.ai_show_key { "Hide" } else { "Show" },
                                            cx,
                                            |app| app.ai_show_key = !app.ai_show_key,
                                        )
                                        .text_size(crate::tpx(11.)),
                                        false,
                                    )),
                            ),
                    )
                })
                .when(is_agent, |col| {
                    col.child(
                        column()
                            .gap_1()
                            .child(
                                row()
                                    .gap_2()
                                    .child(label("CLI Command or Full Path", MUTED).text_size(crate::tpx(12.)))
                                    .child(label(
                                        if cli_found {
                                            "✓ Installed"
                                        } else {
                                            "Not found in PATH"
                                        },
                                        if cli_found { GREEN } else { 0xe0b25c },
                                    ).text_size(crate::tpx(11.))),
                            )
                            .child(
                                self.input(
                                    Field::AiAgentCmd,
                                    prefs.ai.provider.default_agent_command(),
                                    &prefs.ai.agent_command,
                                    cx,
                                )
                                .w(px(340.)),
                            )
                            .child(
                                label(
                                    "Uses your existing local login/subscription for the selected coding agent CLI. Prompts are passed via stdin in the active repository folder.",
                                    MUTED,
                                )
                                .text_size(crate::tpx(11.)),
                            ),
                    )
                    .child({
                        column()
                            .gap_1p5()
                            .child(label("Model Override (optional)", MUTED).text_size(crate::tpx(12.)))
                            .child(
                                row()
                                    .gap_2()
                                    .child(
                                        self.input(
                                            Field::AiModel,
                                            "Leave blank to use the CLI default model",
                                            &prefs.ai.model,
                                            cx,
                                        )
                                        .w(px(340.)),
                                    )
                                    .when(cli_found, |r| {
                                        r.child(outlined(
                                            button(
                                                "pref-ai-query-cli-models",
                                                if self.ai_fetching_models {
                                                    "Querying…"
                                                } else {
                                                    "Query CLI Models"
                                                },
                                                cx,
                                                |app, _, cx| app.fetch_ai_models(cx),
                                            )
                                            .text_size(crate::tpx(11.5)),
                                            false,
                                        ))
                                    }),
                            )
                            .when(!self.ai_fetched_models.is_empty(), |col| {
                                col.child(self.ai_model_list("ai-cli-models-box", format!("reported by {cli_cmd_display}"), cx))
                            })
                    })
                    .when(prefs.ai.provider == ai::AiProvider::CustomAgent, |col| {
                        col.child(
                            column()
                                .gap_1()
                                .child(label("Extra CLI Arguments (optional)", MUTED).text_size(crate::tpx(12.)))
                                .child(
                                    self.input(
                                        Field::AiAgentArgs,
                                        "Add read-only flags if your CLI supports them",
                                        &prefs.ai.agent_args,
                                        cx,
                                    )
                                    .w(px(420.)),
                                ),
                        )
                    })
                })
                .child(
                    column()
                        .gap_1p5()
                        .child(label("Response Timeout (seconds)", MUTED).text_size(crate::tpx(12.)))
                        .child(
                            row()
                                .gap_2()
                                .flex_wrap()
                                .child(
                                    self.input(
                                        Field::AiTimeout,
                                        "300",
                                        &self.prefs_ai_timeout_text,
                                        cx,
                                    )
                                    .w(px(96.)),
                                )
                                .children([30u64, 60, 120, 300, 600, 1200].into_iter().map(
                                    |preset| {
                                        let active =
                                            prefs.ai.effective_timeout_secs() == preset;
                                        outlined(
                                            simple(
                                                ("ai-timeout-preset", preset as usize),
                                                format!("{preset}s"),
                                                cx,
                                                move |app| {
                                                    app.session.preferences.ai.timeout_secs =
                                                        preset;
                                                    app.prefs_ai_timeout_text =
                                                        preset.to_string();
                                                    app.save();
                                                },
                                            )
                                            .text_size(crate::tpx(11.5))
                                            .text_color(rgb(if active { TEXT } else { MUTED })),
                                            active,
                                        )
                                    },
                                )),
                        )
                        .child(
                            label(
                                "Maximum time to wait for an AI API response or CLI coding agent before cancelling (1–3600 seconds).",
                                MUTED,
                            )
                            .text_size(crate::tpx(11.)),
                        ),
                )
                .child(
                    column()
                        .gap_1p5()
                        .child(label("Max Output Tokens", MUTED).text_size(crate::tpx(12.)))
                        .child(
                            row()
                                .gap_2()
                                .flex_wrap()
                                .child(
                                    self.input(
                                        Field::AiMaxTokens,
                                        "16384",
                                        &self.prefs_ai_max_tokens_text,
                                        cx,
                                    )
                                    .w(px(96.)),
                                )
                                .children([1024u32, 2048, 4096, 8192, 16384, 32768].into_iter().map(
                                    |preset| {
                                        let active =
                                            prefs.ai.effective_max_tokens() == preset;
                                        outlined(
                                            simple(
                                                ("ai-max-tokens-preset", preset as usize),
                                                format!("{preset}"),
                                                cx,
                                                move |app| {
                                                    app.session.preferences.ai.max_tokens = preset;
                                                    app.prefs_ai_max_tokens_text =
                                                        preset.to_string();
                                                    app.save();
                                                },
                                            )
                                            .text_size(crate::tpx(11.5))
                                            .text_color(rgb(if active { TEXT } else { MUTED })),
                                            active,
                                        )
                                    },
                                )),
                        )
                        .child(
                            label(
                                "Maximum number of tokens the AI may generate per response (256–131072). Increase for longer code reviews or explanations.",
                                MUTED,
                            )
                            .text_size(crate::tpx(11.)),
                        ),
                )
                .child(
                    column()
                        .gap_1p5()
                        .child(label("Max Diff Size (bytes)", MUTED).text_size(crate::tpx(12.)))
                        .child(
                            row()
                                .gap_2()
                                .flex_wrap()
                                .child(
                                    self.input(
                                        Field::AiMaxPromptChars,
                                        "Auto",
                                        &self.prefs_ai_max_prompt_text,
                                        cx,
                                    )
                                    .w(px(108.)),
                                )
                                .children(
                                    [
                                        (None, "Auto"),
                                        (Some(64_000usize), "64 KB"),
                                        (Some(128_000), "128 KB"),
                                        (Some(256_000), "256 KB"),
                                        (Some(512_000), "512 KB"),
                                        (Some(1_000_000), "1 MB"),
                                        (Some(0), "Unlimited"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(pi, (preset, lbl))| {
                                        let active =
                                            prefs.ai.max_diff_size.map(ai::clamp_diff_size) == preset;
                                        outlined(
                                            simple(
                                                ("ai-max-prompt-preset", pi),
                                                lbl,
                                                cx,
                                                move |app| {
                                                    app.session.preferences.ai.max_diff_size =
                                                        preset;
                                                    app.prefs_ai_max_prompt_text =
                                                        preset.map(|size| size.to_string()).unwrap_or_default();
                                                    app.save();
                                                },
                                            )
                                            .text_size(crate::tpx(11.5))
                                            .text_color(rgb(if active { TEXT } else { MUTED })),
                                            active,
                                        )
                                    }),
                                ),
                        )
                        .child(
                            label(
                                format!(
                                    "The most of a diff that is sent for reviews, messages, explanations and merges (4000–10000000 bytes, or 0 for Unlimited). If a diff does not fit, a warning says what was left out. {}",
                                    ai_limits::describe_auto(&prefs.ai),
                                ),
                                MUTED,
                            )
                            .debug_selector(|| "ai-diff-size-note".into())
                            .whitespace_normal()
                            .text_size(crate::tpx(11.)),
                        ),
                )
                .child(
                    row()
                        .gap_2()
                        .child(outlined(
                            button(
                                "pref-ai-test",
                                if self.ai_busy {
                                    "Testing…"
                                } else {
                                    "Test Connection"
                                },
                                cx,
                                |app, _, cx| app.test_ai_connection(cx),
                            )
                            .text_size(crate::tpx(12.)),
                            false,
                        )),
                )
                .child(
                    column()
                        .gap_1p5()
                        .child(label("Global Instructions", MUTED).text_size(crate::tpx(12.)))
                        .child(row().gap_1p5().flex_wrap().children(
                            [
                                "Keep responses concise",
                                "Use imperative mood",
                                "Technical tone",
                                "Casual tone",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, chip)| {
                                outlined(
                                    simple(("ai-global-chip", i), chip, cx, move |app| {
                                        let cur = &mut app.session.preferences.ai.global_instructions;
                                        if !cur.contains(chip) {
                                            if !cur.trim().is_empty() {
                                                cur.push_str(". ");
                                            }
                                            cur.push_str(chip);
                                            app.save();
                                        }
                                    })
                                    .text_size(crate::tpx(11.))
                                    .text_color(rgb(MUTED)),
                                    false,
                                )
                            }),
                        ))
                        .child(
                            self.input(
                                Field::AiGlobalInstructions,
                                "Optional instructions applied to all AI actions…",
                                &prefs.ai.global_instructions,
                                cx,
                            )
                            .w(px(520.)),
                        ),
                )
                .child(
                    column()
                        .gap_1p5()
                        .child(label("Commit Message Generation Instructions", MUTED).text_size(crate::tpx(12.)))
                        .child(row().gap_1p5().flex_wrap().children(
                            [
                                "Conventional commits format",
                                "50 character limit",
                                "Include issue numbers",
                                "No body descriptions",
                                "Focus on 'what' and 'why'",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, chip)| {
                                outlined(
                                    simple(("ai-commit-chip", i), chip, cx, move |app| {
                                        let cur = &mut app.session.preferences.ai.commit_instructions;
                                        if !cur.contains(chip) {
                                            if !cur.trim().is_empty() {
                                                cur.push_str(". ");
                                            }
                                            cur.push_str(chip);
                                            app.save();
                                        }
                                    })
                                    .text_size(crate::tpx(11.))
                                    .text_color(rgb(MUTED)),
                                    false,
                                )
                            }),
                        ))
                        .child(
                            self.input(
                                Field::AiCommitInstructions,
                                "e.g. Use conventional commits format, keep under 50 chars…",
                                &prefs.ai.commit_instructions,
                                cx,
                            )
                            .w(px(520.)),
                        ),
                )
                .child(
                    column()
                        .gap_1p5()
                        .child(label("Explain Changes Instructions", MUTED).text_size(crate::tpx(12.)))
                        .child(row().gap_1p5().flex_wrap().children(
                            [
                                "Explain business impact",
                                "Use bullet points",
                                "Include affected components",
                                "Beginner-friendly language",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, chip)| {
                                outlined(
                                    simple(("ai-explain-chip", i), chip, cx, move |app| {
                                        let cur = &mut app.session.preferences.ai.explain_instructions;
                                        if !cur.contains(chip) {
                                            if !cur.trim().is_empty() {
                                                cur.push_str(". ");
                                            }
                                            cur.push_str(chip);
                                            app.save();
                                        }
                                    })
                                    .text_size(crate::tpx(11.))
                                    .text_color(rgb(MUTED)),
                                    false,
                                )
                            }),
                        ))
                        .child(
                            self.input(
                                Field::AiExplainInstructions,
                                "e.g. Focus on behavioral impact and edge cases…",
                                &prefs.ai.explain_instructions,
                                cx,
                            )
                            .w(px(520.)),
                        ),
                )
            }
            "External Tools" => column()
                .gap_4()
                .child(label("External Tools", TEXT).text_size(crate::tpx(20.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("External Merge Tool", TEXT).w(px(200.)).flex_shrink_0())
                        .child(row().gap_2().flex_wrap().flex_1().min_w_0().children(
                            [
                                "Git Config Default",
                                "Visual Studio Code",
                                "KDiff3",
                                "Beyond Compare",
                                "Meld",
                                "Kaleidoscope",
                                "P4Merge",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(idx, tool)| {
                                outlined(
                                    simple(("ext-merge", idx), tool, cx, move |app| {
                                        app.session.preferences.external_merge_tool = tool.into();
                                        app.save();
                                    }),
                                    prefs.external_merge_tool == tool,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("External Diff Tool", TEXT).w(px(200.)).flex_shrink_0())
                        .child(row().gap_2().flex_wrap().flex_1().min_w_0().children(
                            [
                                "<Use Merge Tool>",
                                "Git Config Default",
                                "Visual Studio Code",
                                "Kaleidoscope",
                                "Beyond Compare",
                                "Meld",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(idx, tool)| {
                                outlined(
                                    simple(("ext-diff", idx), tool, cx, move |app| {
                                        app.session.preferences.external_diff_tool = tool.into();
                                        app.save();
                                    }),
                                    prefs.external_diff_tool == tool,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("External Editor", TEXT).w(px(200.)).flex_shrink_0())
                        .child(row().gap_2().flex_wrap().flex_1().min_w_0().children(
                            [
                                "Default",
                                "Visual Studio Code",
                                "Cursor",
                                "Zed",
                                "Sublime Text",
                                "IntelliJ IDEA",
                                "Neovim",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(idx, ed)| {
                                outlined(
                                    simple(("ext-ed", idx), ed, cx, move |app| {
                                        app.session.preferences.external_editor = ed.into();
                                        app.save();
                                    }),
                                    prefs.external_editor == ed,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("External Terminal", TEXT).w(px(200.)).flex_shrink_0())
                        .child(row().gap_2().flex_wrap().flex_1().min_w_0().children(
                            ["Terminal", "iTerm", "Warp", "Ghostty", "Alacritty", "Kitty"]
                                .into_iter()
                                .enumerate()
                                .map(|(idx, term)| {
                                    outlined(
                                        simple(("ext-term", idx), term, cx, move |app| {
                                            app.session.preferences.external_terminal = term.into();
                                            app.save();
                                        }),
                                        prefs.external_terminal == term,
                                    )
                                }),
                        )),
                ),
            "SSH" => column()
                .gap_4()
                .child(label("SSH Keys (Local ~/.ssh)", TEXT).text_size(crate::tpx(20.)))
                .child(
                    label(
                        "Manage local SSH public keys without uploading credentials to any external service.",
                        MUTED,
                    )
                    .text_size(crate::tpx(12.)),
                )
                .child(
                    row()
                        .gap_2()
                        .child(
                            self.input(Field::SshKeyName, "id_ed25519_gitscylla", &self.ssh_key_name, cx)
                                .w(px(240.)),
                        )
                        .child(outlined(
                            simple("gen-ssh-key", "Generate Ed25519 Key", cx, |app| {
                                match git::generate_ssh_key(&app.ssh_key_name) {
                                    Ok(msg) => {
                                        app.ssh_keys = git::list_ssh_public_keys();
                                        app.notice = msg;
                                        app.error = false;
                                    }
                                    Err(err) => {
                                        app.notice = err;
                                        app.error = true;
                                    }
                                }
                            }),
                            true,
                        ))
                        .child(outlined(
                            simple("refresh-ssh-keys", "Refresh", cx, |app| {
                                app.ssh_keys = git::list_ssh_public_keys();
                            }),
                            false,
                        )),
                )
                .child(
                    row()
                        .gap_2()
                        .child(outlined(
                            simple("use-ssh-agent", "Use local SSH agent / ~/.ssh/config", cx, |app| {
                                app.session.preferences.ssh_key_path.clear();
                                git::set_selected_ssh_key("");
                                app.save();
                                app.notice = "Using local SSH agent for Git SSH operations".into();
                                app.error = false;
                            }),
                            prefs.ssh_key_path.is_empty(),
                        )),
                )
                .when(self.ssh_keys.is_empty(), |col| {
                    col.child(label("No .pub keys found in ~/.ssh", MUTED))
                })
                .children(self.ssh_keys.iter().enumerate().map(|(idx, (name, pubkey))| {
                    let key_copy = pubkey.clone();
                    let preview: String = pubkey.chars().take(54).collect();
                    let priv_path = crate::platform::home_dir()
                        .map(|h| {
                            h.join(".ssh")
                                .join(name.trim_end_matches(".pub"))
                                .to_string_lossy()
                                .into_owned()
                        })
                        .unwrap_or_default();
                    let is_active = !priv_path.is_empty() && prefs.ssh_key_path == priv_path;
                    let priv_for_btn = priv_path.clone();
                    let name_for_btn = name.clone();
                    row()
                        .p_3()
                        .gap_3()
                        .rounded_md()
                        .bg(rgb(PANEL))
                        .border_1()
                        .border_color(rgb(if is_active { TEAL } else { BORDER }))
                        .child(
                            column()
                                .flex_1()
                                .min_w_0()
                                .child(label(name.clone(), TEXT))
                                .child(label(format!("{preview}…"), MUTED).text_size(crate::tpx(11.))),
                        )
                        .child(outlined(
                            simple(
                                ("use-ssh-key", idx),
                                if is_active { "Active" } else { "Use for Git" },
                                cx,
                                move |app| {
                                    app.session.preferences.ssh_key_path = priv_for_btn.clone();
                                    git::set_selected_ssh_key(&priv_for_btn);
                                    app.save();
                                    app.notice = format!("Selected SSH key {}", name_for_btn);
                                    app.error = false;
                                },
                            ),
                            is_active,
                        ))
                        .child(outlined(
                            button(("copy-ssh", idx), "Copy Public Key", cx, move |app, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(key_copy.clone()));
                                app.notice = "Public SSH key copied to clipboard".into();
                                app.error = false;
                            }),
                            false,
                        ))
                })),
            "Commit Signing" => column()
                .gap_4()
                .child(label("Commit Signing", TEXT).text_size(crate::tpx(20.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("Sign Commits by Default", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-gpg-sign",
                            self.gpg_sign,
                            "Sign every commit made in this repository",
                            cx,
                            |app| app.gpg_sign = !app.gpg_sign,
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Signing Format (gpg.format)", TEXT).w(px(220.)).flex_shrink_0())
                        .child(row().gap_2().children(
                            ["openpgp", "ssh"].into_iter().enumerate().map(|(idx, fmt)| {
                                outlined(
                                    simple(("gpg-fmt", idx), fmt, cx, move |app| {
                                        app.gpg_format = fmt.to_string();
                                    }),
                                    self.gpg_format == fmt,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Signing Key (user.signingkey)", TEXT).w(px(220.)).flex_shrink_0())
                        .child(
                            self.input(Field::SigningKey, "Key ID or SSH public key path", &self.gpg_signing_key, cx)
                                .w(px(300.)),
                        ),
                )
                .child(
                    row().pl(px(236.)).child(outlined(
                        simple("save-gpg-config", "Save for this repository", cx, |app| {
                            if !app.real() {
                                app.notice = "Open a repository to configure commit signing".into();
                                app.error = true;
                                return;
                            }
                            let res = git::edit_local_config_atomically(&app.repo.root, || {
                                let enabled = if app.gpg_sign { "true" } else { "false" };
                                let mut edits = vec![
                                    ["--replace-all", "commit.gpgsign", enabled],
                                    ["--replace-all", "gpg.format", app.gpg_format.as_str()],
                                ];
                                let key = app.gpg_signing_key.trim();
                                if key.is_empty() {
                                    edits.push(["--unset-all", "user.signingkey", ""]);
                                } else {
                                    edits.push(["--replace-all", "user.signingkey", key]);
                                }
                                Ok(edits)
                            });
                            match res {
                                Ok(_) => {
                                    app.notice = "Commit signing settings saved".into();
                                    app.error = false;
                                }
                                Err(err) => {
                                    app.notice = err;
                                    app.error = true;
                                }
                            }
                        }),
                        true,
                    )),
                ),
            "Editor" => column()
                .gap_4()
                .child(label("Editor & Diff View", TEXT).text_size(crate::tpx(20.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("Show Line Numbers", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-line-nums",
                            prefs.show_line_numbers,
                            "Show line numbers in diffs and files",
                            cx,
                            |app| {
                                app.session.preferences.show_line_numbers =
                                    !app.session.preferences.show_line_numbers;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Syntax Highlighting", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-syntax-hl",
                            prefs.syntax_highlighting,
                            "Color code by language",
                            cx,
                            |app| {
                                app.session.preferences.syntax_highlighting =
                                    !app.session.preferences.syntax_highlighting;
                                app.comparison_data = None;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Word Wrap", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-word-wrap",
                            prefs.word_wrap,
                            "Wrap long lines",
                            cx,
                            |app| {
                                app.session.preferences.word_wrap =
                                    !app.session.preferences.word_wrap;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Show Minimap", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-minimap",
                            prefs.show_minimap,
                            "Show code overview minimap in Diff, File, and Blame views",
                            cx,
                            |app| {
                                app.session.preferences.show_minimap =
                                    !app.session.preferences.show_minimap;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Tab Size", TEXT).w(px(220.)).flex_shrink_0())
                        .child(row().gap_2().children(
                            [2usize, 4, 8].into_iter().enumerate().map(|(idx, sz)| {
                                outlined(
                                    simple(("pref-tab-sz", idx), format!("{sz} spaces"), cx, move |app| {
                                        app.session.preferences.tab_size = sz;
                                        app.comparison_data = None;
                                        app.save();
                                    }),
                                    prefs.tab_size == sz,
                                )
                            }),
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Diff Context Lines", TEXT).w(px(220.)).flex_shrink_0())
                        .child(row().gap_2().children(
                            [3usize, 5, 10, 20].into_iter().enumerate().map(|(idx, lines)| {
                                outlined(
                                    simple(("pref-ctx-lines", idx), format!("{lines} lines"), cx, move |app| {
                                        app.session.preferences.diff_context_lines = lines;
                                        app.reload_current_diff();
                                        app.save();
                                    }),
                                    prefs.diff_context_lines == lines,
                                )
                            }),
                        )),
                ),
            "In-App Terminal" => column()
                .gap_4()
                .child(label("In-App Terminal", TEXT).text_size(crate::tpx(20.)))
                .child(
                    row()
                        .gap_4()
                        .child(label("Default Shell", TEXT).w(px(220.)).flex_shrink_0())
                        .child(
                            self.input(
                                Field::TerminalShell,
                                if cfg!(target_os = "windows") {
                                    "powershell.exe"
                                } else if cfg!(target_os = "macos") {
                                    "/bin/zsh"
                                } else {
                                    "/bin/bash"
                                },
                                &self.session.preferences.terminal_shell,
                                cx,
                            )
                            .w(px(280.)),
                        ),
                )
                .child(
                    row().pl(px(236.)).child(outlined(
                        simple("save-shell", "Save", cx, |app| {
                            if app.session.preferences.terminal_shell.trim().is_empty() {
                                app.session.preferences.terminal_shell =
                                    crate::platform::default_shell();
                            }
                            app.save();
                            app.notice = "Terminal shell saved".into();
                            app.error = false;
                        }),
                        true,
                    )),
                ),
            _ => column()
                .gap_4()
                .child(label("General", TEXT).text_size(crate::tpx(20.)))
                .child(
                    row().gap_4().items_start()
                        .child(first_line_label("Ask Before", 24.))
                        .child(column().gap_2()
                            .children(crate::preview::OPTIONAL_CONFIRMATIONS.into_iter().enumerate().map(
                                |(i, (key, title))| checkbox(
                                    ("confirm-operation", i),
                                    !prefs.skip_confirmations.contains(key),
                                    title,
                                    cx,
                                    move |app| {
                                        let skipped = &mut app.session.preferences.skip_confirmations;
                                        if !skipped.remove(key) {
                                            skipped.insert(key.to_owned());
                                        }
                                        app.save();
                                    },
                                ),
                            ))
                            .child(label("Unchecked actions run immediately. Git safety checks still apply.", MUTED)
                                .text_size(crate::tpx(11.)))
                            .child(label("Discarding all changes, hard resets and force pushes always ask.", MUTED)
                                .text_size(crate::tpx(11.)))
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .items_start()
                        .child(first_line_label("Automatic Fetch", 24.))
                        .child(
                            column()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(row().gap_2().children([(0, "Off"), (5, "5 min"), (10, "10 min"), (30, "30 min"), (60, "1 hour")].map(
                                    |(minutes, text)| {
                                        outlined(
                                            simple(("pref-auto-fetch", minutes as usize), text, cx, move |app| {
                                                app.session.preferences.auto_fetch_minutes = minutes;
                                                app.save();
                                                app.auto_fetch_setting_changed();
                                            }),
                                            prefs.auto_fetch_minutes == minutes,
                                        )
                                    },
                                )))
                                .child(
                                    label(
                                        "Keeps the open repository's remote branches up to date. It changes none of your files or branches, and never asks for a password. When off, GitScylla only contacts Git remotes when you ask it to.",
                                        MUTED,
                                    )
                                    .whitespace_normal()
                                    .text_size(crate::tpx(11.)),
                                ),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Auto-Prune", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-auto-prune",
                            prefs.auto_prune,
                            "Prune deleted remote branches on fetch",
                            cx,
                            |app| {
                                app.session.preferences.auto_prune =
                                    !app.session.preferences.auto_prune;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Keep Submodules Up to Date", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-auto-submodules",
                            prefs.auto_update_submodules,
                            "Automatically update all submodules after performing a Git action",
                            cx,
                            |app| {
                                app.session.preferences.auto_update_submodules =
                                    !app.session.preferences.auto_update_submodules;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .items_start()
                        .child(first_line_label("Default Branch Name", 24.))
                        .child(
                            column()
                                .gap_1()
                                .child(
                                    row()
                                        .gap_2()
                                        .child(
                                            self.input(
                                                Field::DefaultBranch,
                                                "main",
                                                &self.session.preferences.default_branch_name,
                                                cx,
                                            )
                                            .w(px(240.)),
                                        )
                                        .child(outlined(
                                            simple("save-default-branch", "Save", cx, |app| {
                                                if app.session.preferences.default_branch_name.trim().is_empty() {
                                                    app.session.preferences.default_branch_name = "main".into();
                                                }
                                                app.save();
                                                app.notice = format!(
                                                    "Default branch name set to {}",
                                                    app.session.preferences.default_branch_name
                                                );
                                                app.error = false;
                                            }),
                                            false,
                                        )),
                                )
                                .child(
                                    label(
                                        "Sets the default branch name when initializing new repositories.",
                                        MUTED,
                                    )
                                    .text_size(crate::tpx(11.)),
                                ),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Merge Backups", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-delete-orig",
                            prefs.delete_orig_files,
                            "Delete “.orig” files after a merge",
                            cx,
                            |app| {
                                app.session.preferences.delete_orig_files =
                                    !app.session.preferences.delete_orig_files;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Commit List", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-commit-descriptions",
                            prefs.show_commit_descriptions,
                            "Show commit descriptions",
                            cx,
                            |app| {
                                app.session.preferences.show_commit_descriptions =
                                    !app.session.preferences.show_commit_descriptions;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Show All Commits in Graph", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-show-all",
                            prefs.show_all_commits,
                            "Load the whole history at once (slower in large repositories)",
                            cx,
                            |app| {
                                app.session.preferences.show_all_commits =
                                    !app.session.preferences.show_all_commits;
                                app.save();
                                if app.real() {
                                    let root = app.repo.root.clone();
                                    app.start("Reload graph", root, vec![], true);
                                }
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .items_start()
                        .child(first_line_label("Initial Commits in Graph", 24.))
                        .child(
                            column()
                                .gap_1()
                                .child(
                                    row()
                                        .gap_2()
                                        .child(
                                            self.input(
                                                Field::InitialCommits,
                                                "2000",
                                                &self.prefs_initial_commits_text,
                                                cx,
                                            )
                                            .w(px(120.)),
                                        )
                                        .child(outlined(
                                            simple("apply-initial-commits", "Save", cx, |app| {
                                                let parsed = app
                                                    .prefs_initial_commits_text
                                                    .trim()
                                                    .parse::<usize>()
                                                    .unwrap_or(2000)
                                                    .max(500);
                                                app.session.preferences.initial_commits = parsed;
                                                app.prefs_initial_commits_text = parsed.to_string();
                                                app.save();
                                                app.notice = format!(
                                                    "Initial commits in graph set to {parsed}"
                                                );
                                                app.error = false;
                                                if app.real() {
                                                    let root = app.repo.root.clone();
                                                    app.start("Reload graph", root, vec![], true);
                                                }
                                            }),
                                            false,
                                        )),
                                )
                                .child(
                                    label(
                                        "Minimum 500. Additional commits load when you scroll or click Load older commits.",
                                        MUTED,
                                    )
                                    .text_size(crate::tpx(11.)),
                                ),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Lazy Load Commits in Graph", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-lazy-load",
                            prefs.lazy_load_commits,
                            "Load older commits while scrolling",
                            cx,
                            |app| {
                                app.session.preferences.lazy_load_commits =
                                    !app.session.preferences.lazy_load_commits;
                                app.save();
                                if app.real() {
                                    let root = app.repo.root.clone();
                                    app.start("Reload graph", root, vec![], true);
                                }
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Remember Tabs", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-remember-tabs",
                            prefs.remember_tabs,
                            "Reopen the same repositories at the next start",
                            cx,
                            |app| {
                                app.session.preferences.remember_tabs =
                                    !app.session.preferences.remember_tabs;
                                app.save();
                            },
                        )),
                )
                .child(
                    row()
                        .gap_4()
                        .items_start()
                        .child(first_line_label("Git Executable", 30.))
                        .child(
                            column()
                                .gap_1()
                                .child(
                                    row()
                                        .px_3()
                                        .h(crate::room(30.))
                                        .rounded_sm()
                                        .bg(rgb(PANEL))
                                        .border_1()
                                        .border_color(rgb(BORDER))
                                        .child(label(self.git_version.clone(), TEXT)),
                                )
                                .child(
                                    label("The Git executable GitScylla uses to execute Git commands", MUTED)
                                        .text_size(crate::tpx(11.)),
                                ),
                        ),
                )
                .child(
                    row()
                        .gap_4()
                        .child(label("Extended Activity Log", TEXT).w(px(220.)).flex_shrink_0())
                        .child(checkbox(
                            "pref-ext-log",
                            prefs.extended_logging,
                            "Show full Git command arguments",
                            cx,
                            |app| {
                                app.session.preferences.extended_logging =
                                    !app.session.preferences.extended_logging;
                                app.save();
                            },
                        )),
                ),
        };

        row()
            .flex_1()
            .min_h_0()
            .bg(rgb(BACKGROUND))
            .child(left)
            .child(self.v_resize_handle(
                "resize-prefs-sidebar",
                ResizeTarget::PrefsSidebar,
                self.session.preferences.prefs_sidebar_width,
                cx,
            ))
            .child(
                column()
                    .id(if self.prefs_section == "AI" { "prefs-ai-content" } else { "prefs-content" })
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_6()
                    .child(content.flex_shrink_0()),
            )
    }

    /// The models that the provider itself offers.
    fn ai_model_list(&self, id: &'static str, source: String, cx: &Context<Self>) -> Div {
        let chosen = self.session.preferences.ai.model.trim().to_owned();
        let all = &self.ai_fetched_models;
        let visible = self.filtered_ai_models();
        let title = match (all.len(), visible.len()) {
            (0, _) => "Click Fetch Models to see what this provider offers.".into(),
            (all, 0) => format!("None of the {all} models match this filter."),
            (all, shown) if shown < all => format!("Showing {shown} of {all} models {source}. Click one to use it."),
            (all, _) => format!("{all} models {source}. Click one to use it."),
        };
        // A short list needs no filter, but one that is in use must stay visible.
        let filter = all.len() > 12 || !self.ai_model_filter.is_empty();
        let scroll = self.ai_models_scroll.clone();
        column()
            .gap_1p5()
            .child(label(title, MUTED).text_size(crate::tpx(11.)))
            .when(!all.is_empty() && filter, |list| {
                list.child(
                    row()
                        .gap_2()
                        .child(self.input(Field::AiModelFilter, "Filter models, such as: claude sonnet", &self.ai_model_filter, cx).w(px(340.)))
                        .when(!self.ai_model_filter.is_empty(), |row| {
                            row.child(
                                outlined(simple("ai-model-filter-clear", "Clear", cx, |app| app.ai_model_filter.clear()), false)
                                    .text_size(crate::tpx(11.)),
                            )
                        }),
                )
            })
            .when(!visible.is_empty(), |list| {
                list.child(
                    gpui::div()
                        .id(id)
                        .debug_selector(|| id.into())
                        .w(px(560.))
                        .max_h(px(200.))
                        .overflow_y_scroll()
                        .track_scroll(&self.ai_models_scroll)
                        // The page below must stay in place while this list scrolls.
                        .on_scroll_wheel(move |_, _, cx| {
                            if scroll.max_offset().height > px(0.) {
                                cx.stop_propagation();
                            }
                        })
                        .p_2()
                        .rounded_md()
                        .bg(rgb(PANEL))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .child(row().w_full().gap_1p5().flex_wrap().children(visible.into_iter().enumerate().map(|(i, model)| {
                            let selected = chosen == *model;
                            let picked = model.clone();
                            outlined(
                                simple(("ai-model-chip", i), model.clone(), cx, move |app| {
                                    app.session.preferences.ai.model = picked.clone();
                                    app.save();
                                })
                                .text_size(crate::tpx(11.))
                                .text_color(rgb(if selected { TEXT } else { MUTED })),
                                selected,
                            )
                        }))),
                )
            })
    }
}
