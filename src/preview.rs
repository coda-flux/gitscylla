use super::*;

pub(crate) struct PatchReview {
    diff: String,
    path: String,
    hunk: Option<usize>,
    lines: Vec<usize>,
}

impl App {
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
