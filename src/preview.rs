use super::*;

pub(crate) struct PatchReview {
    diff: String,
    path: String,
    hunk: Option<usize>,
    lines: Vec<usize>,
}

pub(crate) const OPTIONAL_CONFIRMATIONS: [(&str, &str); 6] = [
    ("lines", "Discard selected lines"),
    ("Discard Hunk", "Discard a block of changes"),
    ("Revert Hunk", "Revert a block from a commit"),
    ("tracked", "Discard unstaged edits in one tracked file"),
    ("Pop stash", "Apply and remove a stash"),
    ("Delete branch", "Delete a local branch without forcing"),
];

impl Preferences {
    fn skip_confirmation(&self, key: &str) -> bool {
        OPTIONAL_CONFIRMATIONS.iter().any(|(id, _)| *id == key)
            && self.skip_confirmations.contains(key)
    }
}

impl App {
    // Only run after the target and all action-specific fields are set.
    // Use the normal confirmation path so the same guards still run.
    pub(crate) fn apply_confirmation_preference(&mut self, key: &str) {
        if self.session.preferences.skip_confirmation(key)
            && self
                .dialog
                .as_ref()
                .is_some_and(|d| matches!(d.preview, Some(Ok(_))))
        {
            self.confirm_dialog();
        }
    }

    pub(crate) fn review_patch(&mut self, kind: &str, hunk: Option<usize>, lines: Vec<usize>) {
        let diff = match self.current_action_diff() {
            Ok(diff) => diff,
            Err(e) => {
                self.notice = e;
                self.error = true;
                return;
            }
        };
        let selected = git::expand_discard_targets(&diff, &lines);
        let mut current = None;
        let mut rows = vec![format!("Working copy  ·  {}", self.file)];
        for (i, line) in diff.lines().enumerate() {
            if line.starts_with("@@ -") {
                current = Some(current.map_or(0, |n| n + 1));
            } else if current.is_some()
                && (if hunk.is_some() {
                    current == hunk
                } else {
                    selected.contains(&i)
                })
            {
                if let Some(s) = line.strip_prefix('+') {
                    rows.push(format!("Remove    {s}"));
                }
                if let Some(s) = line.strip_prefix('-') {
                    rows.push(format!("Restore    {s}"));
                }
            }
        }
        self.dialog(kind, "Reverse these changes in the working copy?");
        if let Some(d) = self.dialog.as_mut() {
            d.preview = Some(Ok(rows.join("\n")));
            d.patch = Some(PatchReview {
                diff,
                path: self.file.clone(),
                hunk,
                lines,
            });
        }
        self.apply_confirmation_preference(if hunk.is_none() { "lines" } else { kind });
    }

    pub(crate) fn confirm_patch(&mut self, kind: &str, p: PatchReview) {
        let result = self.current_action_diff().and_then(|diff| {
            if self.file != p.path || diff != p.diff {
                return Err("The file changed. Review it again.".into());
            }
            match (p.hunk, p.lines.as_slice()) {
                (Some(i), _) => git::discard_hunk(&self.repo.root, &diff, i),
                (_, [i]) => git::discard_line(&self.repo.root, &diff, *i),
                _ => git::discard_lines(&self.repo.root, &diff, &p.lines),
            }
        });
        match result {
            Ok(()) => {
                self.diff_line_selection = None;
                self.start(kind, self.repo.root.clone(), Vec::new(), true);
            }
            Err(e) => {
                self.notice = e;
                self.error = true;
            }
        }
    }
}

#[test]
fn optional_confirmations_are_independent_and_persisted() {
    let mut prefs = Preferences::default();
    assert!(OPTIONAL_CONFIRMATIONS
        .iter()
        .all(|(key, _)| !prefs.skip_confirmation(key)));
    prefs.skip_confirmations.insert("lines".into());
    prefs.skip_confirmations.insert("Reset Hard".into());
    let mut data = serde_json::to_value(&prefs).unwrap();
    let loaded: Preferences = serde_json::from_value(data.clone()).unwrap();
    assert!(loaded.skip_confirmation("lines"));
    assert!(!loaded.skip_confirmation("Discard Hunk"));
    assert!(!loaded.skip_confirmation("Reset Hard"));
    data.as_object_mut().unwrap().remove("skip_confirmations");
    let legacy: Preferences = serde_json::from_value(data).unwrap();
    assert!(!legacy.skip_confirmation("lines"));
}
