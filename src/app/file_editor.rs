//! In-app file editor lifecycle, saving, reverting, and find/replace actions on `App`.

use crate::*;

/// Where the user is with quitting while Git is working.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Quit {
    #[default]
    No,
    /// The user has just agreed to it.
    Agreed,
    /// Quitting has started. Another window can still stop it, but this action needs no second answer.
    Started,
}

impl App {
    pub(crate) fn guard_draft(&mut self) -> bool {
        let Some(editor) = self.file_editor.as_ref().filter(|ed| ed.dirty) else {
            return self.guard_merge_draft();
        };
        let message = format!("{} has unsaved edits. Cancel to keep editing, or discard the draft. Then retry your action.", editor.path);
        self.dialog("Discard unsaved edits", &message);
        true
    }

    /// Asks before quitting while Git is changing the repository.
    pub(crate) fn guard_quit(&mut self) -> bool {
        if self.guard_draft() {
            return true;
        }
        let asks = self.quit == Quit::No;
        let Some(task) = self.task.as_ref().filter(|task| asks && !task.only_reads()) else { return false };
        let message = format!("“{}” is still running. Quitting now could leave it half done.", task.label);
        self.dialog("Quit while Git is working", &message);
        true
    }

    pub(crate) fn guard_merge_draft(&mut self) -> bool {
        let Some(edit) = self.merge.as_ref().filter(|edit| edit.has_unsaved_work()) else { return false };
        let message = format!("The resolution of {} is not saved. Cancel to keep working on it, or discard it. Then retry your action.", edit.path);
        self.dialog("Discard unsaved edits", &message);
        true
    }

    pub(crate) fn open_file_editor(&mut self, path: String) {
        if !self.real() || path.is_empty() {
            return;
        }
        if self.guard_draft() { return; }
        match git::editor_snapshot(&self.repo.root, &path) {
            Ok((text, eol, disk_original)) => {
                self.selected = None;
                self.selected_stash = None;
                self.file_history_state = None;
                self.blame_lines = None;
                self.file = path.clone();
                self.binary_file = None;
                let highlights = syntax::highlight_document(&text, &path);
                self.file_editor = Some(FileEditState {
                    repo_root: self.repo.root.clone(),
                    path,
                    disk_original,
                    original: text.clone(),
                    text,
                    eol,
                    dirty: false,
                    undo_stack: Vec::new(),
                    redo_stack: Vec::new(),
                    preferred_col: None,
                    highlights,
                    find_open: false,
                    replace_open: false,
                    find_query: String::new(),
                    replace_query: String::new(),
                    find_case_sensitive: false,
                    find_matches: Vec::new(),
                    find_current: None,
                });
                self.editor_vscroll.set_offset(gpui::point(px(0.), px(0.)));
                self.editor_hscroll.set_offset(gpui::point(px(0.), px(0.)));
                self.editing = Some(Field::FileEditor);
                self.cursor = 0;
                self.selection_anchor = 0;
                self.editor_reveal_cursor.set(true);
            }
            Err(err) => {
                self.notice = err.clone();
                self.error = true;
                self.show_toast(ToastVariant::Error, "Cannot Edit File", err, 4000);
            }
        }
    }

    pub(crate) fn save_file_editor(&mut self) {
        if !self.real() {
            return;
        }
        let Some(editor) = self.file_editor.as_mut() else {
            return;
        };
        if !editor.repo_root.is_empty() && editor.repo_root != self.repo.root {
            let err = "Active repository changed; reopen the file before saving.".to_string();
            self.notice = err.clone();
            self.error = true;
            self.show_toast(ToastVariant::Error, "Save Blocked", err, 4500);
            return;
        }
        let path = editor.path.clone();
        let text = editor.text.clone();
        let eol = editor.eol;
        if !editor.dirty { return; }
        match git::save_editor_snapshot(&self.repo.root, &path, &text, eol, &editor.disk_original) {
            Ok(saved) => {
                editor.disk_original = saved;
                editor.original = text;
                editor.dirty = false;
                self.notice = format!("Saved {path}");
                self.error = false;
                self.show_toast(ToastVariant::Success, "File Saved", path, 2500);
                self.action("Refresh", &[]);
            }
            Err(err) => {
                self.notice = err.clone();
                self.error = true;
                self.show_toast(ToastVariant::Error, "Save Failed", err, 4500);
            }
        }
    }

    pub(crate) fn revert_file_editor(&mut self) {
        if let Some(editor) = self.file_editor.as_mut() {
            editor.push_undo(self.cursor);
            editor.text = editor.original.clone();
            editor.dirty = false;
            editor.preferred_col = None;
            editor.refresh_highlights();
            if editor.find_open {
                editor.recompute_matches(0);
            } else {
                editor.find_matches.clear();
                editor.find_current = None;
            }
            if self.editing == Some(Field::FileEditor) {
                self.cursor = 0;
                self.selection_anchor = 0;
            }
            self.editor_reveal_cursor.set(true);
            self.notice = format!("Reverted unsaved edits in {}", editor.path);
            self.error = false;
        }
    }

    pub(crate) fn close_file_editor(&mut self) {
        if self.guard_draft() { return; }
        if let Some(editor) = self.file_editor.take() {
            if matches!(
                self.editing,
                Some(Field::FileEditor | Field::EditorFind | Field::EditorReplace)
            ) {
                self.editing = None;
            }
            let path = editor.path;
            if self.file == path {
                self.select_file(path, self.staged_diff);
            }
        }
    }

    pub(crate) fn open_editor_find(&mut self, show_replace: bool) {
        let prefill = if self.editing == Some(Field::FileEditor) {
            self.file_editor.as_ref().and_then(|ed| {
                let c = ed.text.floor_char_boundary(self.cursor.min(ed.text.len()));
                let a = ed
                    .text
                    .floor_char_boundary(self.selection_anchor.min(ed.text.len()));
                if c != a {
                    let s = &ed.text[c.min(a)..c.max(a)];
                    if !s.contains('\n') && s.len() <= 120 {
                        return Some(s.to_string());
                    }
                }
                None
            })
        } else {
            None
        };
        let near = self.cursor;
        if let Some(editor) = self.file_editor.as_mut() {
            editor.find_open = true;
            if show_replace {
                editor.replace_open = true;
            }
            if let Some(q) = prefill {
                editor.find_query = q;
            }
            editor.recompute_matches(near);
            let qlen = editor.find_query.len();
            self.editing = Some(Field::EditorFind);
            self.selection_anchor = 0;
            self.cursor = qlen;
            self.editor_reveal_cursor.set(true);
        }
    }

    pub(crate) fn close_editor_find(&mut self) {
        if let Some(editor) = self.file_editor.as_mut() {
            editor.find_open = false;
            editor.replace_open = false;
            editor.find_matches.clear();
            editor.find_current = None;
            let cur = self.cursor.min(editor.text.len());
            self.editing = Some(Field::FileEditor);
            self.cursor = editor.text.floor_char_boundary(cur);
            self.selection_anchor = self.cursor;
            self.editor_reveal_cursor.set(true);
        }
    }

    pub(crate) fn jump_editor_match(&mut self, forward: bool) {
        let Some(editor) = self.file_editor.as_mut() else {
            return;
        };
        if editor.find_matches.is_empty() {
            editor.recompute_matches(0);
        }
        let n = editor.find_matches.len();
        if n == 0 {
            return;
        }
        let next_idx = match editor.find_current {
            Some(cur) => {
                if forward {
                    (cur + 1) % n
                } else {
                    (cur + n - 1) % n
                }
            }
            None => 0,
        };
        editor.find_current = Some(next_idx);
        let range = editor.find_matches[next_idx].clone();
        if self.editing == Some(Field::FileEditor) {
            self.selection_anchor = range.start;
            self.cursor = range.end;
        }
        self.editor_reveal_cursor.set(true);
    }

    pub(crate) fn replace_current_editor_match(&mut self) {
        let Some(editor) = self.file_editor.as_mut() else {
            return;
        };
        let Some(cur_idx) = editor.find_current else {
            return;
        };
        let Some(range) = editor.find_matches.get(cur_idx).cloned() else {
            return;
        };
        if range.start > range.end
            || range.end > editor.text.len()
            || !editor.text.is_char_boundary(range.start)
            || !editor.text.is_char_boundary(range.end)
        {
            editor.recompute_matches(0);
            return;
        }
        let replacement = editor.replace_query.clone();
        editor.push_undo(range.start);
        editor.text.replace_range(range.clone(), &replacement);
        editor.dirty = editor.text != editor.original;
        editor.refresh_highlights();
        let after = range.start + replacement.len();
        editor.recompute_matches(after);
        if self.editing == Some(Field::FileEditor) {
            self.cursor = after;
            self.selection_anchor = after;
        }
        self.editor_reveal_cursor.set(true);
    }

    pub(crate) fn replace_all_editor_matches(&mut self) {
        let Some(editor) = self.file_editor.as_mut() else {
            return;
        };
        if editor.find_query.is_empty() {
            return;
        }
        editor.recompute_matches(0);
        let count = editor.find_matches.len();
        if count == 0 {
            self.notice = "No matches to replace".into();
            self.error = false;
            return;
        }
        let safe_cur = editor.text.floor_char_boundary(self.cursor.min(editor.text.len()));
        editor.push_undo(safe_cur);
        let replacement = editor.replace_query.clone();
        let mut new_text = String::with_capacity(editor.text.len());
        let mut last = 0usize;
        let mut replaced = 0usize;
        for r in &editor.find_matches {
            if r.start < last
                || r.start > r.end
                || r.end > editor.text.len()
                || !editor.text.is_char_boundary(r.start)
                || !editor.text.is_char_boundary(r.end)
            {
                continue;
            }
            new_text.push_str(&editor.text[last..r.start]);
            new_text.push_str(&replacement);
            last = r.end;
            replaced += 1;
        }
        new_text.push_str(&editor.text[last..]);
        editor.text = new_text;
        editor.dirty = editor.text != editor.original;
        editor.refresh_highlights();
        editor.recompute_matches(0);
        if self.editing == Some(Field::FileEditor) {
            let clamped_cur = editor
                .text
                .floor_char_boundary(self.cursor.min(editor.text.len()));
            self.cursor = clamped_cur;
            self.selection_anchor = clamped_cur;
        }
        self.editor_reveal_cursor.set(true);
        let msg = format!(
            "Replaced {replaced} occurrence{}",
            if replaced == 1 { "" } else { "s" }
        );
        self.notice = msg.clone();
        self.error = false;
        self.show_toast(ToastVariant::Success, "Replace All", msg, 2500);
    }

}
