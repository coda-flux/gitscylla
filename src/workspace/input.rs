use super::code_text::{CodeText, FieldLayout};
use super::text_input::{self, InputSpot};
use super::*;
use crate::text_history::Snapshot;

/// Whether a key on its own types text.
fn is_typing(event: &KeyDownEvent) -> bool {
    event.keystroke.key_char.as_ref().is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

impl App {
    pub(crate) fn input(
        &self,
        field: Field,
        placeholder: &'static str,
        value: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.input_field_with_id(ElementId::from(placeholder), field, placeholder, value, false, false, cx)
    }

    pub(crate) fn input_with_id(
        &self,
        id: impl Into<ElementId>,
        field: Field,
        placeholder: &'static str,
        value: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.input_field_with_id(id.into(), field, placeholder, value, false, false, cx)
    }

    pub(crate) fn dialog_input(
        &self,
        field: Field,
        placeholder: &'static str,
        value: &str,
        masked: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.input_field_with_id(ElementId::from(placeholder), field, placeholder, value, masked, true, cx)
    }


    pub(crate) fn field_text(&self, field: Field) -> Option<&str> {
        match field {
            Field::Filter => Some(self.ref_filter.as_str()),
            Field::Summary => Some(self.summary.as_str()),
            Field::Description => Some(self.description.as_str()),
            Field::Name => Some(self.identity_name.as_str()),
            Field::Email => Some(self.identity_email.as_str()),
            Field::Value => self.dialog.as_ref().map(|d| d.value.as_str()),
            Field::Extra => self.dialog.as_ref().map(|d| d.extra.as_str()),
            Field::Merge => self.merge.as_ref().map(|edit| edit.text.as_str()),
            Field::FileEditor => self.file_editor.as_ref().map(|edit| edit.text.as_str()),
            Field::EditorFind => self.file_editor.as_ref().map(|edit| edit.find_query.as_str()),
            Field::EditorReplace => self
                .file_editor
                .as_ref()
                .map(|edit| edit.replace_query.as_str()),
            Field::BranchSearch => Some(self.branch_search.as_str()),
            Field::CommitSearch => Some(self.commit_search.as_str()),
            Field::DiffSearch => Some(self.diff_search.as_str()),
            Field::RepoSearch => Some(self.repo_search.as_str()),
            Field::CloneRepoSearch => self.dialog.as_ref().map(|d| d.clone_repo_search.as_str()),
            Field::WorktreeSearch => self.dialog.as_ref()?.worktree.as_ref().map(|form| form.search.as_str()),
            Field::LaunchpadSearch => Some(self.launchpad_search.as_str()),
            Field::ConsoleSearch => Some(self.console_search.as_str()),
            Field::AiLogSearch => Some(self.ai_log_search.as_str()),
            Field::FontSearch => Some(self.font_search.as_str()),
            Field::Terminal => None,
            Field::DefaultBranch => Some(self.session.preferences.default_branch_name.as_str()),
            Field::InitialCommits => Some(self.prefs_initial_commits_text.as_str()),
            Field::TerminalShell => Some(self.session.preferences.terminal_shell.as_str()),
            Field::SshKeyName => Some(self.ssh_key_name.as_str()),
            Field::SigningKey => Some(self.gpg_signing_key.as_str()),
            Field::PaletteQuery => Some(self.palette_query.as_str()),
            Field::GitFlowName => Some(self.gitflow_name.as_str()),
            Field::ConfigKey => Some(self.config_key_input.as_str()),
            Field::ConfigVal => Some(self.config_val_input.as_str()),
            Field::GrepQuery => Some(self.grep_query.as_str()),
            Field::AiMergeGuidance => Some(self.ai_merge.guidance.as_str()),
            Field::AiQuestion => Some(self.ai_question.as_str()),
            Field::AiFollowUp => Some(self.ai_follow_up.as_str()),
            Field::FileFilter => Some(self.file_filter.as_str()),
            Field::StashMessage => Some(self.stash_message.as_str()),
            Field::UpstreamBranch => Some(self.upstream_branch_input.as_str()),
            Field::AiEndpoint => Some(self.session.preferences.ai.endpoint.as_str()),
            Field::AiModel => Some(self.session.preferences.ai.model.as_str()),
            Field::AiApiKey => Some(self.session.preferences.ai.api_key.as_str()),
            Field::AiAgentCmd => Some(self.session.preferences.ai.agent_command.as_str()),
            Field::AiModelFilter => Some(self.ai_model_filter.as_str()),
            Field::AiAgentArgs => Some(self.session.preferences.ai.agent_args.as_str()),
            Field::AiTimeout => Some(self.prefs_ai_timeout_text.as_str()),
            Field::AiMaxTokens => Some(self.prefs_ai_max_tokens_text.as_str()),
            Field::AiMaxPromptChars => Some(self.prefs_ai_max_prompt_text.as_str()),
            Field::AiGlobalInstructions => {
                Some(self.session.preferences.ai.global_instructions.as_str())
            }
            Field::AiCommitInstructions => {
                Some(self.session.preferences.ai.commit_instructions.as_str())
            }
            Field::AiExplainInstructions => {
                Some(self.session.preferences.ai.explain_instructions.as_str())
            }
            Field::GitLabServerUrl => Some(self.session.preferences.gitlab.server_url.as_str()),
            Field::GitLabToken => Some(self.gitlab_account.token_input.as_str()),
            Field::GitHubServerUrl => Some(self.session.preferences.github.server_url.as_str()),
            Field::GitHubToken => Some(self.github_account.token_input.as_str()),
            Field::RebaseReword(idx) => self
                .interactive_rebase
                .as_ref()
                .and_then(|st| st.steps.get(idx))
                .map(|s| s.new_message.as_str()),
        }
    }

    fn field_text_mut(&mut self, field: Field) -> Option<&mut String> {
        match field {
            Field::Filter => Some(&mut self.ref_filter),
            Field::Summary => Some(&mut self.summary),
            Field::Description => Some(&mut self.description),
            Field::Name => Some(&mut self.identity_name),
            Field::Email => Some(&mut self.identity_email),
            Field::Value => self.dialog.as_mut().map(|dialog| &mut dialog.value),
            Field::Extra => self.dialog.as_mut().map(|dialog| &mut dialog.extra),
            Field::Merge => self.merge.as_mut().map(|edit| &mut edit.text),
            Field::FileEditor => self.file_editor.as_mut().map(|edit| &mut edit.text),
            Field::EditorFind => self.file_editor.as_mut().map(|edit| &mut edit.find_query),
            Field::EditorReplace => self
                .file_editor
                .as_mut()
                .map(|edit| &mut edit.replace_query),
            Field::BranchSearch => Some(&mut self.branch_search),
            Field::CommitSearch => Some(&mut self.commit_search),
            Field::DiffSearch => Some(&mut self.diff_search),
            Field::RepoSearch => Some(&mut self.repo_search),
            Field::CloneRepoSearch => self.dialog.as_mut().map(|d| &mut d.clone_repo_search),
            Field::WorktreeSearch => self.dialog.as_mut()?.worktree.as_mut().map(|form| &mut form.search),
            Field::LaunchpadSearch => Some(&mut self.launchpad_search),
            Field::ConsoleSearch => Some(&mut self.console_search),
            Field::AiLogSearch => Some(&mut self.ai_log_search),
            Field::FontSearch => Some(&mut self.font_search),
            Field::Terminal => None,
            Field::DefaultBranch => Some(&mut self.session.preferences.default_branch_name),
            Field::InitialCommits => Some(&mut self.prefs_initial_commits_text),
            Field::TerminalShell => Some(&mut self.session.preferences.terminal_shell),
            Field::SshKeyName => Some(&mut self.ssh_key_name),
            Field::SigningKey => Some(&mut self.gpg_signing_key),
            Field::PaletteQuery => Some(&mut self.palette_query),
            Field::GitFlowName => Some(&mut self.gitflow_name),
            Field::ConfigKey => Some(&mut self.config_key_input),
            Field::ConfigVal => Some(&mut self.config_val_input),
            Field::GrepQuery => Some(&mut self.grep_query),
            Field::AiMergeGuidance => Some(&mut self.ai_merge.guidance),
            Field::AiQuestion => Some(&mut self.ai_question),
            Field::AiFollowUp => Some(&mut self.ai_follow_up),
            Field::FileFilter => Some(&mut self.file_filter),
            Field::StashMessage => Some(&mut self.stash_message),
            Field::UpstreamBranch => Some(&mut self.upstream_branch_input),
            Field::AiEndpoint => Some(&mut self.session.preferences.ai.endpoint),
            Field::AiModel => Some(&mut self.session.preferences.ai.model),
            Field::AiApiKey => Some(&mut self.session.preferences.ai.api_key),
            Field::AiAgentCmd => Some(&mut self.session.preferences.ai.agent_command),
            Field::AiModelFilter => Some(&mut self.ai_model_filter),
            Field::AiAgentArgs => Some(&mut self.session.preferences.ai.agent_args),
            Field::AiTimeout => Some(&mut self.prefs_ai_timeout_text),
            Field::AiMaxTokens => Some(&mut self.prefs_ai_max_tokens_text),
            Field::AiMaxPromptChars => Some(&mut self.prefs_ai_max_prompt_text),
            Field::AiGlobalInstructions => {
                Some(&mut self.session.preferences.ai.global_instructions)
            }
            Field::AiCommitInstructions => {
                Some(&mut self.session.preferences.ai.commit_instructions)
            }
            Field::AiExplainInstructions => {
                Some(&mut self.session.preferences.ai.explain_instructions)
            }
            Field::GitLabServerUrl => Some(&mut self.session.preferences.gitlab.server_url),
            Field::GitLabToken => Some(&mut self.gitlab_account.token_input),
            Field::GitHubServerUrl => Some(&mut self.session.preferences.github.server_url),
            Field::GitHubToken => Some(&mut self.github_account.token_input),
            Field::RebaseReword(idx) => self
                .interactive_rebase
                .as_mut()
                .and_then(|st| st.steps.get_mut(idx))
                .map(|s| &mut s.new_message),
        }
    }

    /// Replaces part of a field's text, puts the cursor after it, and updates what depends on the text.
    /// `undo_step` is false while text is being composed, so that undo skips the steps in between.
    pub(crate) fn replace_text(&mut self, field: Field, range: std::ops::Range<usize>, text: &str, undo_step: bool) {
        self.composition = None;
        let cursor = self.cursor;
        let Some(value) = self.field_text_mut(field) else {
            return;
        };
        let before = value.clone();
        let end = range.start + text.len();
        value.replace_range(range, text);
        let after = value.clone();
        self.cursor = end;
        self.selection_anchor = end;
        match field {
            Field::PaletteQuery => self.palette_selected = 0,
            Field::AiModelFilter => self.ai_models_scroll.set_offset(Default::default()),
            Field::AiTimeout => {
                if let Ok(parsed) = self.prefs_ai_timeout_text.trim().parse::<u64>() {
                    self.session.preferences.ai.timeout_secs = parsed.clamp(1, 3600);
                    self.save();
                }
            }
            Field::AiMaxTokens => {
                if let Ok(parsed) = self.prefs_ai_max_tokens_text.trim().parse::<u32>() {
                    self.session.preferences.ai.max_tokens = parsed.clamp(256, 131_072);
                    self.save();
                }
            }
            Field::AiMaxPromptChars => {
                let text = self.prefs_ai_max_prompt_text.trim();
                let size = text.parse().ok().map(ai::clamp_diff_size);
                // An empty field means Auto. Anything else that is no number is not finished yet.
                if text.is_empty() || size.is_some() {
                    self.session.preferences.ai.max_diff_size = size;
                    self.save();
                }
            }
            Field::EditorFind => {
                if let Some(editor) = self.file_editor.as_mut() {
                    editor.recompute_matches(0);
                }
                self.editor_reveal_cursor.set(true);
            }
            Field::FileEditor => {
                if let Some(editor) = self.file_editor.as_mut() {
                    editor.preferred_col = None;
                    if undo_step {
                        if editor.undo_stack.last().is_none_or(|(text, _)| text != &before) {
                            editor.undo_stack.push((before, cursor));
                            editor.limit_undo();
                            editor.redo_stack.clear();
                        }
                    } else if editor.undo_stack.last().is_some_and(|(text, _)| text == &editor.text) {
                        // The composition was cancelled, so there is nothing to undo.
                        editor.undo_stack.pop();
                    }
                    editor.dirty = editor.text != editor.original;
                    editor.refresh_highlights();
                    if editor.find_open {
                        editor.recompute_matches(self.cursor);
                    }
                }
                self.editor_reveal_cursor.set(true);
                self.scroll_editor_to_cursor();
                return;
            }
            Field::Merge => {
                if let Some(edit) = self.merge.as_mut() {
                    edit.typed(before, cursor, undo_step);
                }
                return;
            }
            _ => {}
        }
        if self.keeps_history(field) {
            let kept = self.text_history.take().filter(|(shown, _)| *shown == field);
            let (_, history) = self.text_history.insert(kept.unwrap_or_else(|| (field, Default::default())));
            history.record(Snapshot { text: before, cursor: Some(cursor), choices: Vec::new() }, &after, undo_step);
        }
    }

    /// Passwords and tokens are not kept around.
    fn keeps_history(&self, field: Field) -> bool {
        let credentials = field == Field::Extra && self.dialog.as_ref().is_some_and(|d| d.kind == "Git Credentials");
        !credentials && field != Field::AiApiKey && !self.is_hidden_text(field)
    }

    /// Undoes or redoes typing in a field. The file editor has its own history.
    fn step_text_history(&mut self, field: Field, redo: bool) {
        if field == Field::Merge {
            let cursor = self.cursor;
            if let Some((edit, cursor)) = self.merge.as_mut().and_then(|edit| edit.step_history(cursor, redo).map(|at| (edit, at))) {
                self.cursor = edit.text.floor_char_boundary(cursor.min(edit.text.len()));
                self.selection_anchor = self.cursor;
                self.composition = None;
                self.reveal_cursor.set(true);
            }
            return;
        }
        let Some((_, mut history)) = self.text_history.take_if(|(shown, _)| *shown == field) else { return };
        let text = self.field_text(field).unwrap_or_default().to_owned();
        let length = text.len();
        if let Some(target) = history.step(Snapshot { text, cursor: Some(self.cursor), choices: Vec::new() }, redo) {
            self.replace_text(field, 0..length, &target.text, false);
            self.cursor = target.text.floor_char_boundary(target.cursor.unwrap_or(0).min(target.text.len()));
            self.selection_anchor = self.cursor;
            self.reveal_cursor.set(true);
        }
        self.text_history = Some((field, history));
    }

    pub(super) fn text_index_from_position(
        layout: &FieldLayout,
        raw: &str,
        masked: bool,
        pos: gpui::Point<gpui::Pixels>,
    ) -> usize {
        if raw.is_empty() {
            return 0;
        }
        let disp_idx = layout.index_for_position(pos);
        if masked {
            let char_ix = disp_idx / "•".len();
            raw.char_indices()
                .nth(char_ix)
                .map_or(raw.len(), |(off, _)| off)
        } else {
            raw.floor_char_boundary(disp_idx.min(raw.len()))
        }
    }

    pub(crate) fn word_bounds_at(s: &str, idx: usize) -> (usize, usize) {
        if s.is_empty() {
            return (0, 0);
        }
        let idx = s.floor_char_boundary(idx.min(s.len()));
        let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let target_is_word = s[idx..]
            .chars()
            .next()
            .or_else(|| s[..idx].chars().next_back())
            .is_some_and(is_word);
        let mut start = idx;
        for (off, ch) in s[..idx].char_indices().rev() {
            if is_word(ch) != target_is_word {
                break;
            }
            start = off;
        }
        let mut end = idx;
        for (rel, ch) in s[idx..].char_indices() {
            if is_word(ch) != target_is_word {
                break;
            }
            end = idx + rel + ch.len_utf8();
        }
        (start, end)
    }

    pub(crate) fn line_bounds_at(s: &str, idx: usize) -> (usize, usize) {
        let idx = s.floor_char_boundary(idx.min(s.len()));
        let start = s[..idx].rfind('\n').map_or(0, |i| i + 1);
        let end = s[idx..].find('\n').map_or(s.len(), |i| idx + i);
        (start, end)
    }

    pub(super) fn render_editable_text(
        &self,
        field: Field,
        placeholder: &'static str,
        raw_value: &str,
        masked: bool,
        multiline: bool,
        scroll_handle: Option<ScrollHandle>,
    ) -> (gpui::AnyElement, FieldLayout) {
        let active = self.editing == Some(field);
        let raw_len = raw_value.len();
        let raw_cursor = raw_value.floor_char_boundary(self.cursor.min(raw_len));
        let raw_anchor = raw_value.floor_char_boundary(self.selection_anchor.min(raw_len));
        let selected = active && raw_cursor != raw_anchor;
        let sel_start = raw_cursor.min(raw_anchor);
        let sel_end = raw_cursor.max(raw_anchor);
        let is_placeholder = raw_value.is_empty();

        let display_text = if is_placeholder {
            placeholder.to_string()
        } else if masked {
            "•".repeat(raw_value.chars().count())
        } else {
            raw_value.to_string()
        };

        let bullet_len = "•".len();
        let disp_cursor = if masked {
            raw_value[..raw_cursor].chars().count() * bullet_len
        } else {
            raw_cursor
        };
        let disp_sel_start = if masked {
            raw_value[..sel_start].chars().count() * bullet_len
        } else {
            sel_start
        };
        let disp_sel_end = if masked {
            raw_value[..sel_end].chars().count() * bullet_len
        } else {
            sel_end
        };

        let mut styled = gpui::StyledText::new(display_text);
        let mut highlights = Vec::new();
        if selected && disp_sel_start < disp_sel_end {
            highlights.push((
                disp_sel_start..disp_sel_end,
                gpui::HighlightStyle {
                    color: Some(rgb(0xffffff).into()),
                    background_color: Some(rgb(0x3b6396).into()),
                    ..Default::default()
                },
            ));
        }
        if let Some(range) = self.composed_range(field).filter(|_| !masked) {
            highlights = gpui::combine_highlights(highlights, [(range, text_input::composing_style())]).collect();
        }
        if !highlights.is_empty() {
            styled = styled.with_highlights(highlights);
        }
        let text_layout = FieldLayout::Plain(styled.layout().clone());
        if active && !masked {
            *self.active_text_layout.borrow_mut() = Some((field, text_layout.clone()));
        }

        let caret_layout = text_layout.clone();
        let reveal_flag = self.reveal_cursor.clone();
        let input_spot = self.input_spot.clone();
        let elem = div()
            .relative()
            .flex_shrink_0()
            .when(multiline, |d| d.w_full().pb_2())
            .when(!multiline, |d| d.min_w_full().pr_2().whitespace_nowrap())
            .text_color(rgb(if is_placeholder { MUTED } else { TEXT }))
            .child(styled)
            .when(active, |d| {
                d.child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let caret = if raw_len == 0 {
                                let h = (bounds.size.height - px(2.)).clamp(px(12.), px(18.));
                                gpui::Bounds::new(
                                    gpui::point(bounds.origin.x, bounds.origin.y + px(1.)),
                                    gpui::size(px(1.5), h),
                                )
                            } else {
                                let line_h = caret_layout.line_height();
                                let pos = caret_layout
                                    .position_for_index(disp_cursor)
                                    .unwrap_or(bounds.origin);
                                gpui::Bounds::new(
                                    gpui::point(pos.x, pos.y + px(1.)),
                                    gpui::size(px(1.5), (line_h - px(2.)).max(px(12.))),
                                )
                            };
                            let layout = (raw_len > 0 && !masked).then(|| caret_layout.clone());
                            input_spot.replace(Some(InputSpot { field, layout, caret }));
                            if reveal_flag.replace(false) {
                                if let Some(ref handle) = scroll_handle {
                                    let vp = handle.bounds();
                                    let old_off = handle.offset();
                                    let max = handle.max_offset();
                                    let mut off = old_off;
                                    if multiline {
                                        let pad = px(6.);
                                        if caret.bottom() > vp.bottom() - pad {
                                            off.y -= caret.bottom() - (vp.bottom() - pad);
                                        } else if caret.top() < vp.top() + pad {
                                            off.y += (vp.top() + pad) - caret.top();
                                        }
                                        off.y = off.y.clamp(-max.height, px(0.));
                                    } else {
                                        let pad = px(10.);
                                        if caret.right() > vp.right() - pad {
                                            off.x -= caret.right() - (vp.right() - pad);
                                        } else if caret.left() < vp.left() + pad {
                                            off.x += (vp.left() + pad) - caret.left();
                                        }
                                        off.x = off.x.clamp(-max.width, px(0.));
                                    }
                                    if off != old_off {
                                        handle.set_offset(off);
                                        window.on_next_frame(|window, _| {
                                            window.refresh();
                                        });
                                    }
                                }
                            }
                            if !selected {
                                window.paint_quad(gpui::fill(caret, rgb(0x88b4ff)));
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .into_any_element();

        (elem, text_layout)
    }

    pub(crate) fn borderless_input(
        &self,
        field: Field,
        placeholder: &'static str,
        raw_value: &str,
        multiline: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let scroll_handle = match field {
            Field::Summary => Some(self.summary_scroll.clone()),
            Field::Description => Some(self.description_scroll.clone()),
            _ => None,
        };
        let mut container = div()
            .id(placeholder)
            .flex()
            .min_w_0()
            .cursor(CursorStyle::IBeam)
            .text_size(px(
                self.session.preferences.ui_metrics.commit_input_font * self.zoom_scale(),
            ));
        container = if multiline {
            container.flex_col().items_start().overflow_y_scroll()
        } else {
            container.items_center().overflow_x_scroll()
        };
        if let Some(ref handle) = scroll_handle {
            container = container.track_scroll(handle);
        }

        let (content, text_layout) = self.render_editable_text(
            field,
            placeholder,
            raw_value,
            false,
            multiline,
            scroll_handle,
        );
        let raw_snapshot = raw_value.to_string();

        container.child(content).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |app, ev: &gpui::MouseDownEvent, window, cx| {
                let idx = Self::text_index_from_position(
                    &text_layout,
                    &raw_snapshot,
                    false,
                    ev.position,
                );
                let was_active = app.editing == Some(field);
                app.editing = Some(field);
                if ev.click_count >= 3 {
                    let (s, e) = if multiline {
                        Self::line_bounds_at(&raw_snapshot, idx)
                    } else {
                        (0, raw_snapshot.len())
                    };
                    app.selection_anchor = s;
                    app.cursor = e;
                    app.dragging_text = None;
                } else if ev.click_count == 2 {
                    let (s, e) = Self::word_bounds_at(&raw_snapshot, idx);
                    app.selection_anchor = s;
                    app.cursor = e;
                    app.dragging_text = None;
                } else if ev.modifiers.shift && was_active {
                    app.cursor = idx;
                    app.dragging_text = Some((field, text_layout.clone(), false));
                } else {
                    app.cursor = idx;
                    app.selection_anchor = idx;
                    app.dragging_text = Some((field, text_layout.clone(), false));
                }
                if !app.modal_focus.is_focused(window) {
                    app.focus.focus(window);
                }
                cx.notify();
            }),
        )
    }

    pub(super) fn scroll_editor_to_cursor(&self) {
        let Some(editor) = self.file_editor.as_ref() else {
            return;
        };
        let raw_len = editor.text.len();
        let target_idx = if self.editing == Some(Field::FileEditor) {
            editor.text.floor_char_boundary(self.cursor.min(raw_len))
        } else if let Some(cm) = editor
            .find_current
            .and_then(|i| editor.find_matches.get(i))
        {
            editor.text.floor_char_boundary(cm.start.min(raw_len))
        } else {
            editor.text.floor_char_boundary(self.cursor.min(raw_len))
        };
        let layout_opt = self
            .active_text_layout
            .borrow()
            .as_ref()
            .filter(|(f, _)| *f == Field::FileEditor)
            .map(|(_, l)| l.clone());
        let Some(layout) = layout_opt else {
            return;
        };
        let bounds = layout.bounds();
        if bounds.size.height <= px(0.) && raw_len > 0 {
            return;
        }
        let line_h = layout.line_height().max(px(14.));
        let target_line_idx = editor.text[..target_idx]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        let caret_pos = if raw_len == 0 {
            bounds.origin
        } else {
            layout.position_for_index(target_idx).unwrap_or_else(|| {
                gpui::point(
                    bounds.origin.x,
                    bounds.origin.y + line_h * (target_line_idx as f32),
                )
            })
        };
        let caret_top = caret_pos.y + px(1.);
        let caret_bottom = caret_top + (line_h - px(2.)).max(px(12.));
        let caret_left = caret_pos.x;
        let caret_right = caret_left + px(2.);

        let vp_v = self.editor_vscroll.bounds();
        if vp_v.size.height > px(0.) {
            let old_off = self.editor_vscroll.offset();
            let max_y = self
                .editor_vscroll
                .max_offset()
                .height
                .max((bounds.size.height + px(48.) - vp_v.size.height).max(px(0.)));
            let mut off = old_off;
            let pad = (line_h * 2.0).max(px(32.));
            if caret_bottom > vp_v.bottom() - pad {
                off.y -= caret_bottom - (vp_v.bottom() - pad);
            } else if caret_top < vp_v.top() + pad {
                off.y += (vp_v.top() + pad) - caret_top;
            }
            off.y = off.y.clamp(-max_y, px(0.));
            if (off.y - old_off.y).abs() > px(0.5) {
                self.editor_vscroll.set_offset(off);
            }
        }

        let vp_h = self.editor_hscroll.bounds();
        if vp_h.size.width > px(0.) {
            let old_off = self.editor_hscroll.offset();
            let max_x = self
                .editor_hscroll
                .max_offset()
                .width
                .max((bounds.size.width + px(48.) - vp_h.size.width).max(px(0.)));
            let mut off = old_off;
            let pad = px(48.);
            if caret_right > vp_h.right() - pad {
                off.x -= caret_right - (vp_h.right() - pad);
            } else if caret_left < vp_h.left() + pad {
                off.x += (vp_h.left() + pad) - caret_left;
            }
            off.x = off.x.clamp(-max_x, px(0.));
            if (off.x - old_off.x).abs() > px(0.5) {
                self.editor_hscroll.set_offset(off);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn code_editor_input(
        &self,
        field: Field,
        path: &str,
        placeholder: &'static str,
        raw_value: &str,
        cached_highlights: Option<&[(std::ops::Range<usize>, u32)]>,
        find_matches: &[std::ops::Range<usize>],
        current_match: Option<std::ops::Range<usize>>,
        vscroll: Option<ScrollHandle>,
        hscroll: Option<ScrollHandle>,
        reveal_flag: std::rc::Rc<std::cell::Cell<bool>>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let active = self.editing == Some(field);
        let raw_len = raw_value.len();
        let raw_cursor = raw_value.floor_char_boundary(self.cursor.min(raw_len));
        let raw_anchor = raw_value.floor_char_boundary(self.selection_anchor.min(raw_len));
        let selected = active && raw_cursor != raw_anchor;
        let sel_range = if selected {
            Some(raw_cursor.min(raw_anchor)..raw_cursor.max(raw_anchor))
        } else {
            None
        };
        let is_placeholder = raw_value.is_empty();

        let display_text = if is_placeholder {
            placeholder.to_string()
        } else {
            raw_value.to_string()
        };

        let computed_highlights: std::rc::Rc<syntax::DocumentColors>;
        let syntax_spans: &[(std::ops::Range<usize>, u32)] = if is_placeholder {
            &[]
        } else if let Some(cached) = cached_highlights {
            cached
        } else {
            computed_highlights = syntax::cached_document_colors(raw_value, path);
            &computed_highlights
        };

        let merged = syntax::merge_editor_highlights(
            syntax_spans,
            find_matches,
            current_match.clone(),
            sel_range,
        );
        let merged = match self.composed_range(field) {
            Some(range) => gpui::combine_highlights(merged, [(range, text_input::composing_style())]).collect(),
            None => merged,
        };
        let target_idx = if active {
            raw_cursor
        } else if let Some(ref cm) = current_match {
            raw_value.floor_char_boundary(cm.start.min(raw_len))
        } else {
            raw_cursor
        };
        let styled = CodeText::new(display_text).highlights(merged).cursor(target_idx);
        let text_layout = styled.layout();
        if active {
            *self.active_text_layout.borrow_mut() = Some((field, text_layout.clone()));
        }

        let target_line_idx = raw_value[..target_idx]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        let should_paint_overlay = active || reveal_flag.get();
        let caret_layout = text_layout.clone();
        let raw_snapshot = raw_value.to_string();
        let click_layout = text_layout.clone();
        let click_reveal = reveal_flag.clone();
        let input_spot = self.input_spot.clone();

        let surface_id: usize = match field {
            Field::Merge => 0,
            Field::FileEditor => 1,
            _ => 2,
        };
        div()
            .id(("code-editor-surface", surface_id))
            .relative()
            .flex_shrink_0()
            .min_w_full()
            .min_h_full()
            .pb_6()
            .pr_8()
            .cursor(CursorStyle::IBeam)
            .whitespace_nowrap()
            .text_color(rgb(if is_placeholder { MUTED } else { TEXT }))
            .child(styled)
            .when(should_paint_overlay, |d| {
                d.child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let line_h = if raw_len == 0 {
                                px(17.)
                            } else {
                                caret_layout.line_height().max(px(14.))
                            };
                            let caret_pos = if raw_len == 0 {
                                bounds.origin
                            } else {
                                caret_layout
                                    .position_for_index(target_idx)
                                    .unwrap_or_else(|| {
                                        gpui::point(
                                            bounds.origin.x,
                                            bounds.origin.y + line_h * (target_line_idx as f32),
                                        )
                                    })
                            };
                            if active {
                                // Subtle active-line highlight band
                                let line_band = gpui::Bounds::new(
                                    gpui::point(bounds.origin.x - px(8.), caret_pos.y),
                                    gpui::size(
                                        (bounds.size.width + px(16.)).max(px(2000.)),
                                        line_h,
                                    ),
                                );
                                window.paint_quad(gpui::fill(line_band, gpui::rgba(0x28324448)));
                            }

                            let caret = gpui::Bounds::new(
                                gpui::point(caret_pos.x, caret_pos.y + px(1.)),
                                gpui::size(px(1.8), (line_h - px(2.)).max(px(12.))),
                            );
                            if active {
                                let layout = (raw_len > 0).then(|| caret_layout.clone());
                                input_spot.replace(Some(InputSpot { field, layout, caret }));
                            }
                            if reveal_flag.get() {
                                let mut scrolled = false;
                                let mut measured = false;
                                if let Some(ref vh) = vscroll {
                                    let vp = vh.bounds();
                                    if vp.size.height > px(0.) {
                                        measured = true;
                                        let old_off = vh.offset();
                                        let max_y = vh
                                            .max_offset()
                                            .height
                                            .max((bounds.size.height + px(48.) - vp.size.height).max(px(0.)));
                                        let mut off = old_off;
                                        let pad = (line_h * 2.0).max(px(32.));
                                        if caret.bottom() > vp.bottom() - pad {
                                            off.y -= caret.bottom() - (vp.bottom() - pad);
                                        } else if caret.top() < vp.top() + pad {
                                            off.y += (vp.top() + pad) - caret.top();
                                        }
                                        off.y = off.y.clamp(-max_y, px(0.));
                                        if (off.y - old_off.y).abs() > px(0.5) {
                                            vh.set_offset(off);
                                            scrolled = true;
                                        }
                                    }
                                }
                                if let Some(ref hh) = hscroll {
                                    let vp = hh.bounds();
                                    if vp.size.width > px(0.) {
                                        measured = true;
                                        let old_off = hh.offset();
                                        let max_x = hh
                                            .max_offset()
                                            .width
                                            .max((bounds.size.width + px(48.) - vp.size.width).max(px(0.)));
                                        let mut off = old_off;
                                        let pad = px(48.);
                                        if caret.right() > vp.right() - pad {
                                            off.x -= caret.right() - (vp.right() - pad);
                                        } else if caret.left() < vp.left() + pad {
                                            off.x += (vp.left() + pad) - caret.left();
                                        }
                                        off.x = off.x.clamp(-max_x, px(0.));
                                        if (off.x - old_off.x).abs() > px(0.5) {
                                            hh.set_offset(off);
                                            scrolled = true;
                                        }
                                    }
                                }
                                if measured || (vscroll.is_none() && hscroll.is_none()) {
                                    reveal_flag.set(false);
                                }
                                if scrolled {
                                    window.on_next_frame(|window, _| {
                                        window.refresh();
                                    });
                                }
                            }
                            if active && !selected {
                                window.paint_quad(gpui::fill(caret, rgb(0x88b4ff)));
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |app, ev: &gpui::MouseDownEvent, window, cx| {
                    let idx = Self::text_index_from_position(
                        &click_layout,
                        &raw_snapshot,
                        false,
                        ev.position,
                    );
                    let was_active = app.editing == Some(field);
                    app.editing = Some(field);
                    if field == Field::FileEditor {
                        if let Some(ed) = app.file_editor.as_mut() {
                            ed.preferred_col = None;
                        }
                    }
                    if ev.click_count >= 3 {
                        let (s, e) = Self::line_bounds_at(&raw_snapshot, idx);
                        app.selection_anchor = s;
                        app.cursor = e;
                        app.dragging_text = None;
                    } else if ev.click_count == 2 {
                        let (s, e) = Self::word_bounds_at(&raw_snapshot, idx);
                        app.selection_anchor = s;
                        app.cursor = e;
                        app.dragging_text = None;
                    } else if ev.modifiers.shift && was_active {
                        app.cursor = idx;
                        app.dragging_text = Some((field, click_layout.clone(), false));
                    } else {
                        app.cursor = idx;
                        app.selection_anchor = idx;
                        app.dragging_text = Some((field, click_layout.clone(), false));
                    }
                    click_reveal.set(true);
                    if !app.modal_focus.is_focused(window) {
                        app.focus.focus(window);
                    }
                    cx.notify();
                }),
            )
    }

    pub(crate) fn input_field(
        &self,
        field: Field,
        placeholder: &'static str,
        raw_value: &str,
        masked: bool,
        spacious: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.input_field_with_id(
            ElementId::from(placeholder),
            field,
            placeholder,
            raw_value,
            masked,
            spacious,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn input_field_with_id(
        &self,
        id: ElementId,
        field: Field,
        placeholder: &'static str,
        raw_value: &str,
        masked: bool,
        spacious: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let active = self.editing == Some(field);
        let base = div()
            .id(id)
            .flex()
            .items_center()
            .cursor(CursorStyle::IBeam)
            .border_1()
            .border_color(rgb(if active {
                if spacious { TEAL } else { 0x688aca }
            } else {
                BORDER
            }))
            .bg(rgb(BACKGROUND))
            .overflow_x_scroll();
        let styled_box = if spacious {
            base.min_h(crate::room(34.)).px_3().py_1p5().rounded_md()
        } else {
            base.min_h(crate::room(22.)).px_1().rounded_sm()
        };
        let (content, text_layout) =
            self.render_editable_text(field, placeholder, raw_value, masked, false, None);
        let raw_snapshot = raw_value.to_string();
        styled_box.child(content).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |app, ev: &gpui::MouseDownEvent, window, cx| {
                let idx = Self::text_index_from_position(
                    &text_layout,
                    &raw_snapshot,
                    masked,
                    ev.position,
                );
                let was_active = app.editing == Some(field);
                app.editing = Some(field);
                if ev.click_count >= 3 {
                    app.selection_anchor = 0;
                    app.cursor = raw_snapshot.len();
                    app.dragging_text = None;
                } else if ev.click_count == 2 && !masked {
                    let (s, e) = Self::word_bounds_at(&raw_snapshot, idx);
                    app.selection_anchor = s;
                    app.cursor = e;
                    app.dragging_text = None;
                } else if ev.modifiers.shift && was_active {
                    app.cursor = idx;
                    app.dragging_text = Some((field, text_layout.clone(), masked));
                } else {
                    app.cursor = idx;
                    app.selection_anchor = idx;
                    app.dragging_text = Some((field, text_layout.clone(), masked));
                }
                if !app.modal_focus.is_focused(window) {
                    app.focus.focus(window);
                }
                cx.notify();
            }),
        )
    }

    pub(super) fn dismiss_modal(&mut self) {
        if self.palette_open {
            self.palette_open = false;
            self.palette_query.clear();
        } else {
            // Match the rendering order when one modal opens another.
            let _ = std::mem::take(&mut self.shortcuts_open)
                || self.reflog_entries.take().is_some()
                || self.interactive_rebase.take().is_some()
                || self.stats_contributors.take().is_some()
                || std::mem::take(&mut self.gitflow_open)
                || std::mem::take(&mut self.lfs_open)
                || std::mem::take(&mut self.bisect_open)
                || self.git_config_entries.take().is_some()
                || std::mem::take(&mut self.grep_open)
                || std::mem::take(&mut self.ai_ask_open)
                || self.branch_cleanup.take().is_some()
                || std::mem::take(&mut self.actions_open)
                || {
                    if self
                        .dialog
                        .as_ref()
                        .is_some_and(|d| d.kind == "Commit without Git hooks")
                    {
                        self.push_after_commit = false;
                    }
                    self.dialog.take().is_some()
                };
        }
        self.editing = None;
    }

    pub(super) fn handle_escape(&mut self) -> bool {
        // 1. Floating context menus, popovers, and toolbar dropdowns.
        let had_menu = self.commit_menu.take().is_some()
            | self.ai_compose.take().is_some()
            | std::mem::take(&mut self.ai_merge.open)
            | self.file_menu.take().is_some()
            | self.ref_menu.take().is_some()
            | self.tab_menu.take().is_some()
            | self.diff_line_menu.take().is_some()
            | self.toolbar_prompt.take().is_some()
            | self.hovered_tab.take().is_some()
            | self.hovered_ref_commit.take().is_some()
            | self.hovered_commit.take().is_some()
            | std::mem::take(&mut self.actions_open)
            | std::mem::take(&mut self.branch_menu_open)
            | std::mem::take(&mut self.repo_menu_open)
            | std::mem::take(&mut self.pull_menu_open)
            | std::mem::take(&mut self.graph_columns_open);
        if had_menu {
            self.pending_intent_after_add_remote = None;
            if self.editing == Some(Field::UpstreamBranch) {
                self.editing = None;
            }
            if self.editing == Some(Field::BranchSearch) {
                self.editing = None;
                self.branch_search.clear();
            }
            return true;
        }

        if self.ui_tuner_open {
            if self.font_picker_open.is_some() {
                self.font_picker_open = None;
                self.font_search.clear();
                if self.editing == Some(Field::FontSearch) {
                    self.editing = None;
                }
                return true;
            }
            self.ui_tuner_open = false;
            return true;
        }

        // 3. In-app search bars (diff search / commit search).
        if self
            .file_editor
            .as_ref()
            .is_some_and(|ed| ed.find_open)
        {
            self.close_editor_find();
            return true;
        }
        if self.diff_search_open {
            self.diff_search_open = false;
            self.diff_search.clear();
            self.diff_search_match = None;
            if self.editing == Some(Field::DiffSearch) {
                self.editing = None;
            }
            return true;
        }
        if self.commit_search_open {
            self.commit_search_open = false;
            self.commit_search.clear();
            if self.editing == Some(Field::CommitSearch) {
                self.editing = None;
            }
            return true;
        }

        // 4. Active text input (clear filter inputs & blur).
        if let Some(field) = self.editing.take() {
            match field {
                Field::Filter => self.ref_filter.clear(),
                Field::FileFilter => self.file_filter.clear(),
                Field::RepoSearch => self.repo_search.clear(),
                Field::CloneRepoSearch => {
                    if let Some(d) = self.dialog.as_mut() {
                        d.clone_repo_search.clear();
                    }
                }
                Field::LaunchpadSearch => self.launchpad_search.clear(),
                Field::ConsoleSearch => self.console_search.clear(),
                Field::AiLogSearch => self.ai_log_search.clear(),
                Field::FontSearch => self.font_search.clear(),
                _ => {}
            }
            return true;
        }

        // 5. Preferences view.
        if self.settings {
            self.settings = false;
            return true;
        }

        // 6. Three-way merge editor, in-app file editor, then Blame overlay, then File History / Diff View -> back to Commit Graph.
        if self.merge.is_some() {
            self.close_merge_editor();
            return true;
        }
        if self.file_editor.is_some() {
            self.close_file_editor();
            return true;
        }
        if self.blame_lines.take().is_some() {
            return true;
        }
        if !self.file.is_empty() || self.file_history_state.is_some() {
            self.file.clear();
            self.file_history_state = None;
            self.file_view = false;
            self.binary_file = None;
            self.comparison_data = None;
            self.whitespace_diff = None;
            return true;
        }

        // 7. Commit comparison mode.
        if self.compare_commit.take().is_some() {
            if let Some(sel) = self.selected {
                self.select_commit(sel);
            }
            return true;
        }

        // 8. Active sidebar/file/repo filters or solo branch filter.
        if !self.ref_filter.is_empty() {
            self.ref_filter.clear();
            return true;
        }
        if !self.file_filter.is_empty() {
            self.file_filter.clear();
            return true;
        }
        if self.tab == "Repository Management" && !self.repo_search.is_empty() {
            self.repo_search.clear();
            return true;
        }
        if self.solo_branch.take().is_some() {
            return true;
        }

        // 9. Bottom drawers (activity log, then terminal when not typing inside it).
        if self.activity_open {
            self.activity_open = false;
            return true;
        }
        if self.terminal_open {
            self.terminal_open = false;
            return true;
        }

        self.tab == "Repository Management" && self.leave_repository_management()
    }

    pub(super) fn keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.platform && key.modifiers.control && key.key == "space" {
            window.show_character_palette();
            cx.stop_propagation();
            return;
        }
        let was_editing = self.editing.is_some();
        if self.handle_key(event, window, cx) {
            // The system's text input delivers the text, so accents and other languages can be composed.
            cx.propagate();
        } else if (was_editing || self.editing.is_some())
            && !key.modifiers.platform
            && !key.modifiers.control
        {
            // This key has done its work and must not also be typed.
            cx.stop_propagation();
        }
    }

    /// Runs shortcuts and editing keys. Returns true for a key that should type text.
    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut typed = false;
        let key = &event.keystroke;
        let in_modal = self.modal_focus.is_focused(window) || self.has_focused_popup();
        let palette_shortcut =
            palette_shortcut_applies(key, in_modal, self.palette_open, self.dialog.is_some());
        if in_modal {
            cx.stop_propagation();
            if palette_shortcut {
                self.dismiss_modal();
                cx.notify();
                return false;
            }
            if key.key == "escape" {
                if self.has_modal_open() {
                    self.dismiss_modal();
                } else {
                    self.handle_escape();
                }
                cx.notify();
                return false;
            }
            if (key.modifiers.platform || key.modifiers.control)
                && matches!(key.key.as_str(), "c" | "C")
                && self.editing.is_none()
            {
                if let Some(dialog) = &self.dialog {
                    if !dialog.value.trim().is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(dialog.value.clone()));
                        self.notice = "Copied dialog text to clipboard".into();
                        self.error = false;
                        cx.notify();
                    }
                }
                return false;
            }
            if !self.is_editing_active_popup() {
                return false;
            }
        }
        if !in_modal && key.modifiers.control && !key.modifiers.platform && key.key == "`" {
            self.open_or_toggle_terminal();
            cx.stop_propagation();
            cx.notify();
            return false;
        }
        if !in_modal && self.editing == Some(Field::Terminal) && self.terminal_open {
            if let Some(pty) = self.terminals.get(self.active_terminal) {
                if key.modifiers.platform && key.key == "v" {
                    if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        pty.paste(&text);
                    }
                    cx.notify();
                    return false;
                }
                if key.modifiers.control && !key.modifiers.platform {
                    if let Some(b) = key.key.bytes().next() {
                        if key.key.len() == 1 && b.is_ascii_alphabetic() {
                            let ctrl = (b.to_ascii_lowercase() - b'a') + 1;
                            pty.write_bytes(&[ctrl]);
                            cx.notify();
                            return false;
                        }
                    }
                }
                if !key.modifiers.platform && !key.modifiers.control {
                    let seq: Option<&[u8]> = match key.key.as_str() {
                        "enter" => Some(b"\r"),
                        "backspace" => Some(b"\x7f"),
                        "tab" => Some(b"\t"),
                        "escape" => Some(b"\x1b"),
                        "up" => Some(b"\x1b[A"),
                        "down" => Some(b"\x1b[B"),
                        "right" => Some(b"\x1b[C"),
                        "left" => Some(b"\x1b[D"),
                        "home" => Some(b"\x1b[H"),
                        "end" => Some(b"\x1b[F"),
                        "delete" => Some(b"\x1b[3~"),
                        _ => None,
                    };
                    if let Some(bytes) = seq {
                        pty.write_bytes(bytes);
                        cx.notify();
                        return false;
                    }
                    if is_typing(event) {
                        if !event.is_held {
                            return true;
                        }
                        pty.write_bytes(key.key_char.as_deref().unwrap_or_default().as_bytes());
                        cx.notify();
                        return false;
                    }
                }
            }
        }
        if palette_shortcut {
            self.toggle_command_palette();
            cx.stop_propagation();
            cx.notify();
            return false;
        }
        // Shortcuts that change the repository only work while it is on screen.
        let repo_shown = !self.settings && self.in_repo_view();
        if !in_modal
            && self.editing.is_none()
            && repo_shown
            && (key.modifiers.platform || key.modifiers.control)
            && matches!(key.key.as_str(), "z" | "Z" | "y" | "Y")
        {
            // With a text open, undo belongs to the text and never to the repository.
            if self.file_editor.is_some() {
                self.editing = Some(Field::FileEditor);
            } else if self.merge.is_some() {
                self.editing = Some(Field::Merge);
            }
        }
        'shortcut: {
            if in_modal || !(key.modifiers.platform || key.modifiers.control) {
                break 'shortcut;
            }
            match key.key.as_str() {
                "tab" if key.modifiers.control && !key.modifiers.platform => {
                    self.switch_repo_tab_by_offset(if key.modifiers.shift { -1 } else { 1 });
                }
                "," if key.modifiers.control && self.dialog.is_none() => {
                    self.open_preferences();
                }
                "r" | "R" if self.dialog.is_none() && self.real() => {
                    self.refresh_workspace();
                }
                "n" | "N" if self.dialog.is_none() && self.editing.is_none() => {
                    self.dialog("Clone repository", "");
                }
                "i" | "I" if self.dialog.is_none() && self.editing.is_none() => {
                    self.pick_init();
                }
                "e" | "E" if key.modifiers.shift && self.dialog.is_none() && self.real() => {
                    if let Err(err) = crate::platform::open_in_editor(
                        std::path::Path::new(&self.repo.root),
                        &self.session.preferences.external_editor,
                    ) {
                        self.notice = format!("Could not open editor: {err}");
                        self.error = true;
                    }
                }
                "j" | "J" if self.editing.is_none() && self.dialog.is_none() => {
                    self.sidebar_collapsed = !self.sidebar_collapsed;
                }
                "k" | "K" if self.editing.is_none() && self.dialog.is_none() => {
                    self.inspector_collapsed = !self.inspector_collapsed;
                }
                "s" | "S" if self.dialog.is_none() && self.merge.is_some() => {
                    self.save_merge_conflict();
                }
                "s" | "S" if self.dialog.is_none() && self.file_editor.is_some() => {
                    self.save_file_editor();
                }
                "w" | "W" if self.dialog.is_none() && !self.settings => {
                    if self.merge.is_some() {
                        self.close_merge_editor();
                    } else if self.tab == "Repository Management" {
                        if !self.leave_repository_management() {
                            break 'shortcut;
                        }
                    } else if !self.file.is_empty() {
                        if self.guard_draft() { break 'shortcut; }
                        self.file.clear();
                        self.file_editor = None;
                        self.file_history_state = None;
                        self.blame_lines = None;
                        self.file_view = false;
                        self.binary_file = None;
                        self.comparison_data = None;
                        self.whitespace_diff = None;
                        if matches!(
                            self.editing,
                            Some(
                                Field::FileEditor
                                    | Field::EditorFind
                                    | Field::EditorReplace
                                    | Field::DiffSearch
                            )
                        ) {
                            self.editing = None;
                        }
                    } else if let Some(doc) = self.active_doc_tab() {
                        self.close_doc_tab(doc, window, cx);

                    } else if self.real() {
                        let current = self.repo.root.clone();
                        self.close_repo_tab(&current, window, cx);
                    } else {
                        break 'shortcut;
                    }
                }
                "t" | "T" if self.dialog.is_none() && key.modifiers.shift => {
                    self.reopen_closed_tab();
                }
                "t" | "T" if self.dialog.is_none() => {
                    self.show_repository_management();
                }
                "}" | "]" if key.key == "}" || key.modifiers.shift => {
                    self.switch_repo_tab_by_offset(1);
                }
                "{" | "[" if key.key == "{" || key.modifiers.shift => {
                    self.switch_repo_tab_by_offset(-1);
                }
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"
                    if self.editing.is_none() && self.dialog.is_none() =>
                {
                    self.switch_repo_tab_index(usize::from(key.key.as_bytes()[0] - b'1'));
                }
                "enter"
                    if matches!(self.editing, Some(Field::Summary | Field::Description))
                        && repo_shown
                        && self.can_commit() =>
                {
                    self.commit();
                }
                "enter"
                    if self.editing == Some(Field::StashMessage)
                        && repo_shown
                        && self.real()
                        && self.task.is_none()
                        && self.repo.change_count() > 0 =>
                {
                    if self.repo.has_conflicts() {
                        self.notice = "Resolve conflicted files before stashing changes.".into();
                        self.error = true;
                    } else {
                        let msg = self.stash_message.trim().to_string();
                        let mut args: Vec<&str> = vec!["stash", "push"];
                        if self.stash_include_untracked {
                            args.push("-u");
                        }
                        if !msg.is_empty() {
                            args.push("-m");
                            args.push(&msg);
                        }
                        self.action("Stash", &args);
                        self.stash_message.clear();
                        self.stash_tab_active = false;
                        self.editing = None;
                    }
                }
                "=" | "+" => {
                    self.adjust_zoom(10);
                }
                "-" | "_" => {
                    self.adjust_zoom(-10);
                }
                "0" if self.editing.is_none() => {
                    self.set_zoom(100);
                }
                "o" | "O" if key.modifiers.alt => self.show_repository_management(),
                "o" | "O" => self.pick_open(),
                "b" | "B" => self.dialog("Create branch", ""),
                "\\" if self.editing.is_none() => {
                    self.sidebar_collapsed = !self.sidebar_collapsed;
                }
                "f" | "F" if key.modifiers.alt && self.file_editor.is_some() => {
                    self.open_editor_find(true);
                }
                "h" | "H" if self.file_editor.is_some() => {
                    self.open_editor_find(true);
                }
                "g" | "G" if self.file_editor.is_some() => {
                    self.jump_editor_match(!key.modifiers.shift);
                }
                "f" | "F" if key.modifiers.alt => {
                    self.sidebar_collapsed = false;
                    self.editing = Some(Field::Filter);
                    self.cursor = self.ref_filter.len();
                    self.selection_anchor = self.cursor;
                }
                "f" | "F" if key.modifiers.shift => {
                    self.open_grep();
                }
                "a" | "A" if key.modifiers.shift => self.open_ai_question(),
                "f" | "F" => {
                    if self.file_editor.is_some() {
                        self.open_editor_find(false);
                    } else if !self.file.is_empty() {
                        self.diff_search_open = true;
                        self.editing = Some(Field::DiffSearch);
                        self.cursor = self.diff_search.len();
                        self.selection_anchor = self.cursor;
                    } else {
                        self.commit_search_open = true;
                        self.editing = Some(Field::CommitSearch);
                        self.cursor = self.commit_search.len();
                        self.selection_anchor = self.cursor;
                    }
                }
                "l" | "L" if repo_shown => {
                    let args = PullMode::FetchAll.args(self.session.preferences.auto_prune);
                    self.action("Fetch", &args);
                }
                "s" | "S" if key.modifiers.shift && repo_shown => self.stage_all_changes_with_empty_dirs(),
                "u" | "U" if key.modifiers.shift && repo_shown => {
                    self.action("Unstage all", &["reset", "--mixed", "HEAD"])
                }
                "z" | "Z" if repo_shown && self.editing.is_none() && key.modifiers.shift => self.perform_redo(),
                "y" | "Y" if repo_shown && self.editing.is_none() => self.perform_redo(),
                "z" | "Z" if repo_shown && self.editing.is_none() => self.perform_undo(),
                "m" | "M" if key.modifiers.shift && self.dialog.is_none() && self.real() => {
                    self.write_commit_message();
                }
                "enter" if repo_shown && self.can_commit() => self.commit(),
                "enter" if repo_shown && self.task.is_some() => {
                    self.busy();
                }
                _ => break 'shortcut,
            }
            cx.stop_propagation();
            cx.notify();
            return false;
        }
        if !in_modal
            && key.modifiers.alt
            && !key.modifiers.platform
            && !key.modifiers.control
            && self.editing.is_none()
            && self.dialog.is_none()
        {
            match key.key.as_str() {
                "down" if !self.file.is_empty() => {
                    self.jump_diff_hunk(true);
                    cx.stop_propagation();
                    cx.notify();
                    return false;
                }
                "up" if !self.file.is_empty() => {
                    self.jump_diff_hunk(false);
                    cx.stop_propagation();
                    cx.notify();
                    return false;
                }
                "t" | "T" if self.real() => {
                    if let Err(err) = crate::platform::open_in_terminal(
                        std::path::Path::new(&self.repo.root),
                        &self.session.preferences.external_terminal,
                    ) {
                        self.notice = format!("Could not open terminal: {err}");
                        self.error = true;
                    }
                    cx.notify();
                    return false;
                }
                "o" | "O" if self.real() => {
                    if let Err(err) = crate::platform::open_path(std::path::Path::new(&self.repo.root)) {
                        self.notice = format!("Could not open file manager: {err}");
                        self.error = true;
                    }
                    cx.notify();
                    return false;
                }
                _ => {}
            }
        }
        if key.key == "escape" {
            if self.handle_escape() {
                cx.stop_propagation();
                cx.notify();
            }
            return false;
        }
        if !in_modal
            && self.editing.is_none()
            && !self.settings
            && !self.file.is_empty()
            && self.dialog.is_none()
            && !self.palette_open
            && !self.session.preferences.word_wrap
            && !key.modifiers.platform
            && !key.modifiers.control
            && !key.modifiers.alt
        {
            match key.key.as_str() {
                "right" => {
                    self.diff_hscroll = (self.diff_hscroll + 64.0).min(self.diff_hscroll_max.get());
                    cx.notify();
                    return false;
                }
                "left" => {
                    self.diff_hscroll = (self.diff_hscroll - 64.0).max(0.0);
                    cx.notify();
                    return false;
                }
                _ => {}
            }
        }
        if !in_modal
            && self.editing.is_none()
            && !self.settings
            && self.in_repo_view()
            && self.file.is_empty()
            && self.dialog.is_none()
            && !self.palette_open
            && !key.modifiers.platform
            && !key.modifiers.control
        {
            let solo_ids = self.solo_branch.as_ref().map(|(_, ids)| ids);
            let query = self.commit_search.trim().to_lowercase();
            let is_visible_commit = |idx: usize| -> bool {
                let Some(c) = self.repo.commits.get(idx) else {
                    return false;
                };
                solo_ids.is_none_or(|ids| ids.contains(&c.id))
                    && !self.hidden_branches.values().any(|ids| ids.contains(&c.id))
                    && (query.is_empty()
                        || c.subject.to_lowercase().contains(&query)
                        || c.author.to_lowercase().contains(&query)
                        || c.refs.to_lowercase().contains(&query)
                        || c.id.to_lowercase().starts_with(&query))
            };
            match key.key.as_str() {
                "down" | "j" if !self.repo.commits.is_empty() => {
                    let start = match self.selected {
                        None => 0,
                        Some(i) => i.saturating_add(1),
                    };
                    if let Some(next) = (start..self.repo.commits.len()).find(|&i| is_visible_commit(i)) {
                        self.select_commit(next);
                        self.scroll_history_to_commit(next);
                    }
                    cx.notify();
                    return false;
                }
                "up" | "k" => {
                    if let Some(cur) = self.selected {
                        if let Some(prev) = (0..cur).rev().find(|&i| is_visible_commit(i)) {
                            self.select_commit(prev);
                            self.scroll_history_to_commit(prev);
                        } else if query.is_empty() {
                            self.working_tree();
                            self.history_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
                        }
                    }
                    cx.notify();
                    return false;
                }
                "enter" if self.selected.is_some() => {
                    if let Some(first) = self.commit_files.first().cloned() {
                        self.select_file(first, false);
                        cx.notify();
                        return false;
                    }
                }
                _ => {}
            }
        }
        if !in_modal
            && self.editing.is_none()
            && !self.settings
            && self.in_repo_view()
            && self.dialog.is_none()
            && !self.palette_open
            && !key.modifiers.platform
            && !key.modifiers.control
            && !key.modifiers.alt
            && self.file_history_state.is_some()
        {
            if let Some(hist) = &self.file_history_state {
                let len = hist.entries.len();
                let cur = hist.selected_idx;
                match key.key.as_str() {
                    "down" if cur + 1 < len => {
                        self.select_file_history_commit(cur + 1);
                        cx.notify();
                        return false;
                    }
                    "up" if cur > 0 => {
                        self.select_file_history_commit(cur - 1);
                        cx.notify();
                        return false;
                    }
                    _ => {}
                }
            }
        }
        if let Some(field) = self.editing {
            if field == Field::PaletteQuery && !key.modifiers.platform && !key.modifiers.control {
                match key.key.as_str() {
                    "up" => {
                        self.palette_selected = self.palette_selected.saturating_sub(1);
                        cx.notify();
                        return false;
                    }
                    "down" => {
                        let count = self.palette_items().len();
                        if count > 0 {
                            self.palette_selected = (self.palette_selected + 1).min(count - 1);
                        }
                        cx.notify();
                        return false;
                    }
                    "enter" => {
                        let items = self.palette_items();
                        if let Some(entry) = items.get(self.palette_selected.min(items.len().saturating_sub(1))) {
                            self.run_palette_entry(entry.clone(), cx);
                        }
                        cx.notify();
                        return false;
                    }
                    _ => {}
                }
            }
            if field == Field::DiffSearch
                && key.key == "enter"
                && !key.modifiers.platform
                && !key.modifiers.control
            {
                self.jump_diff_search(!key.modifiers.shift);
                cx.notify();
                return false;
            }
            if field == Field::CommitSearch
                && key.key == "enter"
                && !key.modifiers.platform
                && !key.modifiers.control
            {
                self.jump_commit_search(!key.modifiers.shift);
                cx.notify();
                return false;
            }
            if field == Field::GrepQuery
                && key.key == "enter"
                && !key.modifiers.platform
                && !key.modifiers.control
            {
                self.run_grep();
                cx.notify();
                return false;
            }
            if matches!(field, Field::AiQuestion | Field::AiFollowUp)
                && key.key == "enter"
                && !key.modifiers.platform
                && !key.modifiers.control
            {
                self.ask_codebase_ai(field == Field::AiFollowUp, cx);
                cx.notify();
                return false;
            }
            if field == Field::CloneRepoSearch
                && key.key == "enter"
                && !key.modifiers.platform
                && !key.modifiers.control
            {
                let tab = self.dialog.as_ref().map_or("", |dialog| dialog.clone_source_tab);
                if let Some(host) = GitHost::from_name(tab) {
                    self.search_projects_to_clone(host);
                }
                cx.notify();
                return false;
            }
            if let (Field::RepoSearch, Some(host)) = (field, GitHost::from_name(self.repo_mgmt_tab)) {
                if key.key == "enter" && !key.modifiers.platform && !key.modifiers.control {
                    self.fetch_browse_projects(host, &self.repo_search.clone());
                    cx.notify();
                    return false;
                }
            }
            if matches!(field, Field::Value | Field::Extra | Field::WorktreeSearch)
                && !key.modifiers.platform
                && !key.modifiers.control
                && self.worktree_form_key(field, &key.key, key.modifiers.shift)
            {
                cx.notify();
                return false;
            }
            if matches!(field, Field::Value | Field::Extra)
                && !key.modifiers.platform
                && !key.modifiers.control
            {
                if let Some(dialog) = &self.dialog {
                    let has_extra = matches!(
                        dialog.kind.as_str(),
                        "Add remote"
                            | "Edit remote URL"
                            | "Clone repository"
                            | "Add submodule"
                            | "Create tag"
                            | "Create tag at commit"
                            | "Git Credentials"
                    );
                    let extra_required = matches!(
                        dialog.kind.as_str(),
                        "Add remote"
                            | "Edit remote URL"
                            | "Clone repository"
                            | "Add submodule"
                            | "Git Credentials"
                    );
                    if key.key == "tab" && has_extra {
                        let next = if field == Field::Value {
                            Field::Extra
                        } else {
                            Field::Value
                        };
                        let next_len = if next == Field::Value {
                            dialog.value.len()
                        } else {
                            dialog.extra.len()
                        };
                        self.editing = Some(next);
                        self.cursor = next_len;
                        self.selection_anchor = next_len;
                        cx.notify();
                        return false;
                    }
                    if key.key == "enter" {
                        if field == Field::Value && extra_required && dialog.extra.trim().is_empty() {
                            self.editing = Some(Field::Extra);
                            self.cursor = dialog.extra.len();
                            self.selection_anchor = dialog.extra.len();
                            cx.notify();
                            return false;
                        }
                        let valid = (!dialog.value.trim().is_empty() || dialog.kind == "Save stash")
                            && (!extra_required || !dialog.extra.trim().is_empty());
                        if valid && !matches!(dialog.kind.as_str(), "Discard unsaved edits" | "Quit while Git is working") {
                            self.confirm_dialog();
                            cx.notify();
                            return false;
                        }
                    }
                }
            }
            let initial_pref_col = if field == Field::FileEditor {
                self.file_editor.as_ref().and_then(|e| e.preferred_col)
            } else {
                None
            };
            let multiline = matches!(field, Field::Description | Field::Merge | Field::FileEditor);
            // Edited through `replace_text`, which also updates everything that depends on the text.
            let value = self.field_text(field).map(str::to_owned);
            if let Some(value) = value.as_ref() {
                let cursor = value.floor_char_boundary(self.cursor.min(value.len()));
                let anchor = value.floor_char_boundary(self.selection_anchor.min(value.len()));
                let mut selection = cursor.min(anchor)..cursor.max(anchor);
                let previous = value[..cursor]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(offset, _)| offset);
                let next = value[cursor..]
                    .chars()
                    .next()
                    .map_or(cursor, |ch| cursor + ch.len_utf8());
                let command = key.modifiers.platform || key.modifiers.control;
                let prev_word = |s: &str, pos: usize| -> usize {
                    let mut idx = pos;
                    let bytes = s[..pos].char_indices().rev().peekable();
                    let mut saw_word = false;
                    for (off, ch) in bytes {
                        let is_word = ch.is_alphanumeric() || ch == '_';
                        if saw_word && !is_word {
                            return idx;
                        }
                        if is_word {
                            saw_word = true;
                        }
                        idx = off;
                    }
                    0
                };
                let next_word = |s: &str, pos: usize| -> usize {
                    let mut saw_word = false;
                    for (rel, ch) in s[pos..].char_indices() {
                        let is_word = ch.is_alphanumeric() || ch == '_';
                        if saw_word && !is_word {
                            return pos + rel;
                        }
                        if is_word {
                            saw_word = true;
                        }
                    }
                    s.len()
                };
                if !command && key.key == "tab" {
                    if field == Field::EditorFind && !key.modifiers.shift {
                        if let Some(editor) = self.file_editor.as_mut() {
                            editor.replace_open = true;
                            let rlen = editor.replace_query.len();
                            self.editing = Some(Field::EditorReplace);
                            self.selection_anchor = 0;
                            self.cursor = rlen;
                        }
                        cx.notify();
                        return false;
                    } else if field == Field::EditorReplace && key.modifiers.shift {
                        if let Some(editor) = self.file_editor.as_ref() {
                            let flen = editor.find_query.len();
                            self.editing = Some(Field::EditorFind);
                            self.selection_anchor = 0;
                            self.cursor = flen;
                        }
                        cx.notify();
                        return false;
                    }
                    if field == Field::Summary && !key.modifiers.shift {
                        self.editing = Some(Field::Description);
                        self.cursor = self.description.len();
                        self.selection_anchor = self.cursor;
                        self.reveal_cursor.set(true);
                        cx.notify();
                        return false;
                    } else if field == Field::Description && key.modifiers.shift {
                        self.editing = Some(Field::Summary);
                        self.cursor = self.summary.len();
                        self.selection_anchor = self.cursor;
                        self.reveal_cursor.set(true);
                        cx.notify();
                        return false;
                    }
                }
                if !command && key.key == "enter" && field == Field::EditorFind {
                    self.jump_editor_match(!key.modifiers.shift);
                    cx.notify();
                    return false;
                }
                if !command && key.key == "enter" && field == Field::EditorReplace {
                    self.replace_current_editor_match();
                    cx.notify();
                    return false;
                }
                if !command && key.key == "enter" && field == Field::AiModelFilter {
                    // Only a clear match is chosen, because models differ a lot in price.
                    if let [only] = self.filtered_ai_models().as_slice() {
                        self.session.preferences.ai.model = (*only).clone();
                        self.editing = None;
                        self.save();
                    }
                    cx.notify();
                    return false;
                }
                if !command && key.key == "enter" && matches!(field, Field::AiApiKey | Field::AiEndpoint) {
                    self.editing = None;
                    self.save();
                    self.reload_ai_models(field == Field::AiApiKey, cx);
                    cx.notify();
                    return false;
                }
                if !command && key.key == "enter" && field == Field::AiTimeout {
                    let parsed = self
                        .prefs_ai_timeout_text
                        .trim()
                        .parse::<u64>()
                        .unwrap_or(ai::DEFAULT_TIMEOUT_SECS)
                        .clamp(1, 3600);
                    self.session.preferences.ai.timeout_secs = parsed;
                    self.prefs_ai_timeout_text = parsed.to_string();
                    self.editing = None;
                    self.save();
                    cx.notify();
                    return false;
                }
                if !command && key.key == "enter" && field == Field::AiMaxTokens {
                    let parsed = self
                        .prefs_ai_max_tokens_text
                        .trim()
                        .parse::<u32>()
                        .unwrap_or(ai::DEFAULT_MAX_TOKENS)
                        .clamp(256, 131_072);
                    self.session.preferences.ai.max_tokens = parsed;
                    self.prefs_ai_max_tokens_text = parsed.to_string();
                    self.editing = None;
                    self.save();
                    cx.notify();
                    return false;
                }
                if !command && key.key == "enter" && field == Field::AiMaxPromptChars {
                    let size = self.prefs_ai_max_prompt_text.trim().parse().ok().map(ai::clamp_diff_size);
                    self.session.preferences.ai.max_diff_size = size;
                    self.prefs_ai_max_prompt_text = size.map(|size| size.to_string()).unwrap_or_default();
                    self.editing = None;
                    self.save();
                    cx.notify();
                    return false;
                }
                if !command && key.key == "enter" && field == Field::AiMergeGuidance {
                    self.editing = None;
                    self.ask_ai_merge_again();
                    cx.notify();
                    return false;
                }
                if !command && key.key == "enter" && field == Field::UpstreamBranch {
                    self.submit_toolbar_prompt();
                    cx.notify();
                    return false;
                }
                if !command && key.key == "enter" && field == Field::Summary {
                    self.editing = Some(Field::Description);
                    self.cursor = self.description.len();
                    self.selection_anchor = self.cursor;
                    self.reveal_cursor.set(true);
                    cx.notify();
                    return false;
                }
                if command && field == Field::FileEditor {
                    if matches!(key.key.as_str(), "z" | "Z") {
                        if let Some(editor) = self.file_editor.as_mut() {
                            if key.modifiers.shift {
                                if let Some((next_text, next_cur)) = editor.redo_stack.pop() {
                                    editor.undo_stack.push((editor.text.clone(), self.cursor));
                                    editor.text = next_text;
                                    editor.dirty = editor.text != editor.original;
                                    editor.preferred_col = None;
                                    editor.refresh_highlights();
                                    self.cursor = editor
                                        .text
                                        .floor_char_boundary(next_cur.min(editor.text.len()));
                                    self.selection_anchor = self.cursor;
                                    editor.recompute_matches(self.cursor);
                                    self.reveal_cursor.set(true);
                                    self.editor_reveal_cursor.set(true);
                                }
                            } else if let Some((prev_text, prev_cur)) = editor.undo_stack.pop() {
                                editor.redo_stack.push((editor.text.clone(), self.cursor));
                                editor.text = prev_text;
                                editor.dirty = editor.text != editor.original;
                                editor.preferred_col = None;
                                editor.refresh_highlights();
                                self.cursor = editor
                                    .text
                                    .floor_char_boundary(prev_cur.min(editor.text.len()));
                                self.selection_anchor = self.cursor;
                                editor.recompute_matches(self.cursor);
                                self.reveal_cursor.set(true);
                                self.editor_reveal_cursor.set(true);
                            }
                        }
                        cx.notify();
                        return false;
                    }
                    if matches!(key.key.as_str(), "y" | "Y") {
                        if let Some(editor) = self.file_editor.as_mut() {
                            if let Some((next_text, next_cur)) = editor.redo_stack.pop() {
                                editor.undo_stack.push((editor.text.clone(), self.cursor));
                                editor.limit_undo();
                                editor.text = next_text;
                                editor.dirty = editor.text != editor.original;
                                editor.preferred_col = None;
                                editor.refresh_highlights();
                                self.cursor = editor
                                    .text
                                    .floor_char_boundary(next_cur.min(editor.text.len()));
                                self.selection_anchor = self.cursor;
                                editor.recompute_matches(self.cursor);
                                self.reveal_cursor.set(true);
                                self.editor_reveal_cursor.set(true);
                            }
                        }
                        cx.notify();
                        return false;
                    }
                }
                if command && matches!(key.key.as_str(), "z" | "Z" | "y" | "Y") {
                    self.step_text_history(field, key.modifiers.shift || matches!(key.key.as_str(), "y" | "Y"));
                    cx.notify();
                    return false;
                }
                if !command && key.key == "tab" && key.modifiers.shift && matches!(field, Field::FileEditor | Field::Merge) {
                    let line_start = value[..cursor].rfind('\n').map_or(0, |i| i + 1);
                    let line_end = value[line_start..]
                        .find('\n')
                        .map_or(value.len(), |rel| line_start + rel);
                    let line = &value[line_start..line_end];
                    let remove_len = if line.starts_with('\t') {
                        1
                    } else {
                        line.bytes().take(4).take_while(|&b| b == b' ').count()
                    };
                    if remove_len > 0 {
                        self.replace_text(field, line_start..line_start + remove_len, "", true);
                        self.cursor = if cursor >= line_start + remove_len { cursor - remove_len } else { line_start };
                        self.selection_anchor = self.cursor;
                        self.reveal_cursor.set(true);
                    }
                    cx.notify();
                    return false;
                }
                self.reveal_cursor.set(true);
                if field == Field::FileEditor {
                    self.editor_reveal_cursor.set(true);
                }
                let mut insertion = None;
                let mut updated_pref_col: Option<usize> = None;
                let move_vertical = |text: &str, cur: usize, delta_lines: isize, pref_col: Option<usize>| -> (usize, usize) {
                    let line_start = text[..cur].rfind('\n').map_or(0, |i| i + 1);
                    let current_col = text[line_start..cur].chars().count();
                    let target_col = pref_col.unwrap_or(current_col);
                    let mut starts: Vec<(usize, usize)> = Vec::new();
                    let mut off = 0usize;
                    for chunk in text.split('\n') {
                        starts.push((off, off + chunk.len()));
                        off += chunk.len() + 1;
                    }
                    let cur_line_idx = starts
                        .iter()
                        .position(|&(s, e)| cur >= s && cur <= e)
                        .unwrap_or(0);
                    let target_line_idx = (cur_line_idx as isize + delta_lines)
                        .clamp(0, starts.len().saturating_sub(1) as isize) as usize;
                    let (ts, te) = starts[target_line_idx];
                    let new_cur = text[ts..te]
                        .char_indices()
                        .nth(target_col)
                        .map_or(te, |(rel, _)| ts + rel);
                    (new_cur, target_col)
                };
                if command {
                    match key.key.as_str() {
                        "a" | "A" => {
                            self.selection_anchor = 0;
                            self.cursor = value.len();
                        }
                        "left" => {
                            let line_start = value[..cursor].rfind('\n').map_or(0, |index| index + 1);
                            let line_end = value[line_start..]
                                .find('\n')
                                .map_or(value.len(), |rel| line_start + rel);
                            let first_non_ws = value[line_start..line_end]
                                .char_indices()
                                .find(|(_, ch)| !ch.is_whitespace())
                                .map_or(line_start, |(rel, _)| line_start + rel);
                            self.cursor = if cursor <= first_non_ws {
                                line_start
                            } else {
                                first_non_ws
                            };
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "right" => {
                            self.cursor = value[cursor..]
                                .find('\n')
                                .map_or(value.len(), |index| cursor + index);
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "up" | "home" => {
                            self.cursor = 0;
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "down" | "end" => {
                            self.cursor = value.len();
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "backspace" => {
                            if selection.is_empty() {
                                let line_start =
                                    value[..cursor].rfind('\n').map_or(0, |index| index + 1);
                                selection = line_start..cursor;
                            }
                            insertion = Some(String::new());
                        }
                        "delete" => {
                            if selection.is_empty() {
                                let line_end = value[cursor..]
                                    .find('\n')
                                    .map_or(value.len(), |index| cursor + index);
                                selection = cursor..line_end;
                            }
                            insertion = Some(String::new());
                        }
                        "c" | "C" | "x" | "X" if !selection.is_empty() => {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                value[selection.clone()].to_owned(),
                            ));
                            if matches!(key.key.as_str(), "x" | "X") {
                                insertion = Some(String::new());
                            }
                        }
                        "v" | "V" => {
                            insertion =
                                cx.read_from_clipboard()
                                    .and_then(|clip| clip.text())
                                    .map(|text| {
                                        if multiline {
                                            text.replace("\r\n", "\n").replace('\r', "\n")
                                        } else {
                                            text.replace(['\r', '\n'], " ")
                                        }
                                    })
                        }
                        _ => {}
                    }
                } else {
                    match key.key.as_str() {
                        "left" | "right" | "home" | "end" => {
                            self.cursor = match key.key.as_str() {
                                "home" => {
                                    let line_start =
                                        value[..cursor].rfind('\n').map_or(0, |index| index + 1);
                                    let line_end = value[line_start..]
                                        .find('\n')
                                        .map_or(value.len(), |rel| line_start + rel);
                                    let first_non_ws = value[line_start..line_end]
                                        .char_indices()
                                        .find(|(_, ch)| !ch.is_whitespace())
                                        .map_or(line_start, |(rel, _)| line_start + rel);
                                    if cursor <= first_non_ws {
                                        line_start
                                    } else {
                                        first_non_ws
                                    }
                                }
                                "end" => value[cursor..]
                                    .find('\n')
                                    .map_or(value.len(), |index| cursor + index),
                                "left" if key.modifiers.alt => prev_word(value, cursor),
                                "right" if key.modifiers.alt => next_word(value, cursor),
                                "left" if !selection.is_empty() && !key.modifiers.shift => {
                                    selection.start
                                }
                                "right" if !selection.is_empty() && !key.modifiers.shift => {
                                    selection.end
                                }
                                "left" => previous,
                                _ => next,
                            };
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "pageup" | "pagedown" if multiline => {
                            let delta = if key.key == "pageup" { -25 } else { 25 };
                            let (new_cur, col) =
                                move_vertical(value, cursor, delta, initial_pref_col);
                            self.cursor = new_cur;
                            updated_pref_col = Some(col);
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "up" if multiline => {
                            if key.modifiers.alt && matches!(field, Field::FileEditor | Field::Merge) {
                                // Jump to previous paragraph boundary
                                let mut pos = value[..cursor].rfind('\n').unwrap_or(0);
                                while pos > 0 {
                                    let prev_nl = value[..pos].rfind('\n');
                                    let line_start = prev_nl.map_or(0, |i| i + 1);
                                    if value[line_start..pos].trim().is_empty() && line_start < cursor {
                                        pos = line_start;
                                        break;
                                    }
                                    pos = prev_nl.unwrap_or(0);
                                }
                                self.cursor = pos;
                            } else if matches!(field, Field::FileEditor | Field::Merge) {
                                let (new_cur, col) =
                                    move_vertical(value, cursor, -1, initial_pref_col);
                                self.cursor = new_cur;
                                updated_pref_col = Some(col);
                            } else {
                                let visual_next = self
                                    .active_text_layout
                                    .borrow()
                                    .as_ref()
                                    .filter(|(f, _)| *f == field)
                                    .and_then(|(_, layout)| {
                                        let pos = layout.position_for_index(cursor)?;
                                        let line_h = layout.line_height();
                                        let target = gpui::point(pos.x, pos.y - line_h * 0.5);
                                        Some(Self::text_index_from_position(
                                            layout, value, false, target,
                                        ))
                                    });
                                if let Some(next_idx) = visual_next {
                                    self.cursor = next_idx;
                                } else {
                                    let (new_cur, _) = move_vertical(value, cursor, -1, None);
                                    self.cursor = new_cur;
                                }
                            }
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "down" if multiline => {
                            if key.modifiers.alt && matches!(field, Field::FileEditor | Field::Merge) {
                                // Jump to next paragraph boundary
                                let mut pos = value[cursor..]
                                    .find('\n')
                                    .map_or(value.len(), |rel| cursor + rel + 1);
                                while pos < value.len() {
                                    let next_nl = value[pos..]
                                        .find('\n')
                                        .map_or(value.len(), |rel| pos + rel);
                                    if value[pos..next_nl].trim().is_empty() {
                                        break;
                                    }
                                    pos = if next_nl < value.len() { next_nl + 1 } else { value.len() };
                                }
                                self.cursor = pos;
                            } else if matches!(field, Field::FileEditor | Field::Merge) {
                                let (new_cur, col) =
                                    move_vertical(value, cursor, 1, initial_pref_col);
                                self.cursor = new_cur;
                                updated_pref_col = Some(col);
                            } else {
                                let visual_next = self
                                    .active_text_layout
                                    .borrow()
                                    .as_ref()
                                    .filter(|(f, _)| *f == field)
                                    .and_then(|(_, layout)| {
                                        let pos = layout.position_for_index(cursor)?;
                                        let line_h = layout.line_height();
                                        let target = gpui::point(pos.x, pos.y + line_h * 1.5);
                                        Some(Self::text_index_from_position(
                                            layout, value, false, target,
                                        ))
                                    });
                                if let Some(next_idx) = visual_next {
                                    self.cursor = next_idx;
                                } else {
                                    let (new_cur, _) = move_vertical(value, cursor, 1, None);
                                    self.cursor = new_cur;
                                }
                            }
                            if !key.modifiers.shift {
                                self.selection_anchor = self.cursor;
                            }
                        }
                        "backspace" | "delete" => {
                            if selection.is_empty() {
                                selection = if key.key == "backspace" {
                                    if key.modifiers.alt {
                                        prev_word(value, cursor)..cursor
                                    } else {
                                        previous..cursor
                                    }
                                } else if key.modifiers.alt {
                                    cursor..next_word(value, cursor)
                                } else {
                                    cursor..next
                                };
                            }
                            insertion = Some(String::new());
                        }
                        "enter" if multiline => {
                            if field == Field::FileEditor {
                                let line_start = value[..selection.start]
                                    .rfind('\n')
                                    .map_or(0, |i| i + 1);
                                let indent: String = value[line_start..selection.start]
                                    .chars()
                                    .take_while(|&c| c == ' ' || c == '\t')
                                    .collect();
                                insertion = Some(format!("\n{indent}"));
                            } else {
                                insertion = Some("\n".into());
                            }
                        }
                        "tab" if matches!(field, Field::FileEditor | Field::Merge) => {
                            insertion = Some("    ".into());
                        }
                        _ if is_typing(event) => {
                            // Code repeats a held key. Other fields let the system offer accents for it.
                            if event.is_held && matches!(field, Field::FileEditor | Field::Merge) {
                                insertion = key.key_char.clone();
                            } else {
                                typed = true;
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(text) = insertion {
                    self.replace_text(field, selection, &text, true);
                } else if field == Field::FileEditor {
                    if let Some(editor) = self.file_editor.as_mut() {
                        editor.preferred_col = updated_pref_col;
                    }
                    self.editor_reveal_cursor.set(true);
                    self.scroll_editor_to_cursor();
                }
            }
        }
        cx.notify();
        typed
    }

    pub(crate) fn pick_init(&mut self) {
        self.pending_pick = Some(crate::PendingPick::InitRepo);
    }

}
