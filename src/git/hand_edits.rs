//! Choosing a side of a conflict without losing what was changed by hand elsewhere in the result.

use super::*;
use crate::text_history::Snapshot;
use std::ops::Range;

/// A replaced part of a text, as line ranges before and after.
type Change = (Range<usize>, Range<usize>);

/// Lists what differs between two texts.
fn changes(old: &[String], new: &[&str]) -> Result<Vec<Change>, String> {
    let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
    let joined = |lines: &mut dyn Iterator<Item = &str>| lines.flat_map(|line| [line, "\n"]).collect::<String>();
    std::fs::write(folder.path().join("old"), joined(&mut old.iter().map(String::as_str))).map_err(|e| e.to_string())?;
    std::fs::write(folder.path().join("new"), joined(&mut new.iter().copied())).map_err(|e| e.to_string())?;
    let output = git_command()
        .current_dir(folder.path())
        .args(["diff", "--no-index", "--no-ext-diff", "--no-textconv", "--no-color", "--text", "--unified=0", "--inter-hunk-context=0", "old", "new"])
        .output()
        .map_err(|e| e.to_string())?;
    // 1 means that there are differences.
    if !matches!(output.status.code(), Some(0 | 1)) {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    // "start,count", where an empty range starts after the line it names.
    let range = |text: &str| {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        let (start, count) = (start.parse::<usize>().ok()?, count.parse::<usize>().ok()?);
        let start = if count == 0 { start } else { start.checked_sub(1)? };
        Some(start..start + count)
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("@@ -")?.split_once(" @@"))
        .map(|(header, _)| {
            let (old, new) = header.split_once(" +").ok_or("Unexpected diff")?;
            Ok((range(old).ok_or("Unexpected diff")?, range(new).ok_or("Unexpected diff")?))
        })
        .collect()
}

/// Puts new lines in some places of `old` into `text`, which is `old` after more edits.
/// Edits outside those places stay. An edit that reaches into one of them is replaced.
fn replace_places(old: &[String], text: &[&str], places: &[(Range<usize>, &[String])]) -> Result<Vec<String>, String> {
    let mut edits: Vec<(Range<usize>, Vec<&str>)> = changes(old, text)?
        .into_iter()
        .filter(|(edit, _)| !places.iter().any(|(place, _)| edit.start < place.end && place.start < edit.end))
        .map(|(edit, new)| (edit, text[new].to_vec()))
        .collect();
    edits.extend(places.iter().map(|(place, lines)| (place.clone(), lines.iter().map(String::as_str).collect())));
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut out = Vec::new();
    let mut at = 0;
    for (range, lines) in edits {
        out.extend(old[at..range.start].iter().cloned());
        out.extend(lines.into_iter().map(str::to_owned));
        at = range.end;
    }
    out.extend(old[at..].iter().cloned());
    Ok(out)
}

impl ConflictEdit {
    /// The state that undo goes back to.
    fn snapshot(&self, cursor: Option<usize>) -> Snapshot {
        let choices = self.segments.iter().filter_map(|segment| match segment {
            ConflictSegment::Conflict(hunk) => Some(hunk.choice),
            ConflictSegment::Common(_) => None,
        });
        Snapshot { text: self.text.clone(), cursor, choices: choices.collect() }
    }

    /// Sets the choice of some conflicts and puts it into the result.
    pub(super) fn choose(&mut self, change: impl Fn(&ConflictHunk) -> Option<HunkChoice>) {
        let before = self.snapshot(None);
        let edited = self.is_manually_edited();
        let old = conflict_lines(&self.segments);
        let mut chosen = Vec::new();
        for (index, segment) in self.segments.iter_mut().enumerate() {
            if let ConflictSegment::Conflict(hunk) = segment {
                if let Some(choice) = change(hunk) {
                    hunk.choice = choice;
                    chosen.push(index);
                }
            }
        }
        let new = conflict_lines(&self.segments);
        let kept = edited.then(|| {
            let mut starts = vec![0];
            starts.extend(old.iter().scan(0, |end, lines| {
                *end += lines.len();
                Some(*end)
            }));
            let places: Vec<_> = chosen.iter().map(|&at| (starts[at]..starts[at + 1], new[at].as_slice())).collect();
            replace_places(&old.concat(), &self.text.lines().collect::<Vec<_>>(), &places)
        });
        self.text = match kept {
            Some(Ok(lines)) => join_lines(&lines, self.text.ends_with('\n') || (self.text.is_empty() && self.trailing_newline)),
            // Undo brings back what this loses.
            _ => join_lines(&new.concat(), self.trailing_newline),
        };
        self.history.record(before, &self.text, true);
    }

    /// Goes back to the file as it was, without any choice or edit.
    pub fn reset_choices(&mut self) {
        let before = self.snapshot(None);
        for segment in &mut self.segments {
            if let ConflictSegment::Conflict(hunk) = segment {
                hunk.choice = HunkChoice::Unresolved;
            }
        }
        self.text = self.original.replace("\r\n", "\n");
        self.history.record(before, &self.text, true);
    }

    /// Replaces the whole result.
    pub fn set_text(&mut self, text: String) {
        let before = self.snapshot(None);
        self.text = text;
        self.history.record(before, &self.text, true);
    }

    /// Remembers what the text was before the user typed.
    pub(crate) fn typed(&mut self, text: String, cursor: usize, step: bool) {
        let before = Snapshot { text, ..self.snapshot(Some(cursor)) };
        self.history.record(before, &self.text, step);
    }

    /// Undoes or redoes a change of the result. Returns where the cursor was.
    pub(crate) fn step_history(&mut self, cursor: usize, redo: bool) -> Option<usize> {
        let snapshot = self.history.step(self.snapshot(Some(cursor)), redo)?;
        self.text = snapshot.text;
        let mut choices = snapshot.choices.into_iter();
        for segment in &mut self.segments {
            if let ConflictSegment::Conflict(hunk) = segment {
                hunk.choice = choices.next().unwrap_or(hunk.choice);
            }
        }
        Some(snapshot.cursor.unwrap_or(cursor))
    }
}

#[cfg(test)]
mod tests {
    use super::patch_tests::Random;
    use super::*;

    fn edit(text: &str) -> ConflictEdit {
        ConflictEdit {
            original: text.into(),
            text: text.into(),
            segments: parse_conflict_segments(text),
            stages: vec![1],
            trailing_newline: text.ends_with('\n'),
            history: Default::default(),
            ..ConflictEdit::sample_for_preview()
        }
    }

    fn conflict(name: &str) -> String {
        format!("<<<<<<< HEAD\n{name} ours\n=======\n{name} theirs\n>>>>>>> topic\n")
    }

    #[test]
    fn choosing_a_side_keeps_what_was_edited_by_hand() {
        let start = format!("top\n\n{}middle\n{}end\n", conflict("one"), conflict("two"));
        let mut result = edit(&start);
        // The first conflict is resolved by hand, and a shared line is changed too.
        result.text = result.text.replace(&conflict("one"), "one by hand\n").replace("top", "top, changed");
        result.set_hunk_choice(1, HunkChoice::Theirs);
        assert_eq!(result.text, "top, changed\n\none by hand\nmiddle\ntwo theirs\nend\n");
        result.toggle_hunk_side(1, false);
        assert_eq!(result.text, "top, changed\n\none by hand\nmiddle\ntwo ours\ntwo theirs\nend\n");
        result.set_hunk_choice(1, HunkChoice::Neither);
        assert_eq!(result.text, "top, changed\n\none by hand\nmiddle\nend\n");
        // A choice for the conflict itself replaces what was written for it, and undo brings that back.
        result.set_hunk_choice(0, HunkChoice::Ours);
        assert_eq!(result.text, "top, changed\n\none ours\nmiddle\nend\n");
        assert_eq!(result.step_history(3, false), Some(3));
        assert_eq!(result.text, "top, changed\n\none by hand\nmiddle\nend\n");
        assert_eq!(result.resolved_hunks(), 1);
        result.accept_all(HunkChoice::Theirs);
        assert_eq!(result.text, "top, changed\n\none theirs\nmiddle\ntwo theirs\nend\n");
        result.reset_choices();
        assert_eq!((result.text.as_str(), result.resolved_hunks()), (start.as_str(), 0));
        result.step_history(0, false);
        assert_eq!((result.text.as_str(), result.resolved_hunks()), ("top, changed\n\none theirs\nmiddle\ntwo theirs\nend\n", 2));
    }

    #[test]
    fn edits_at_the_ends_of_the_file_are_kept() {
        for (typed, expected) in [
            (format!("new\n{}", conflict("one")), "new\none ours\n"),
            (format!("{}new\n", conflict("one")), "one ours\nnew\n"),
            (format!("{}new", conflict("one")), "one ours\nnew"),
            (String::new(), "one ours\n"),
        ] {
            let mut result = edit(&conflict("one"));
            result.text = typed;
            result.set_hunk_choice(0, HunkChoice::Ours);
            assert_eq!(result.text, expected);
        }
    }

    #[test]
    fn random_hand_edits_outside_a_conflict_always_survive() {
        let random = &mut Random(7);
        for round in 0..150 {
            let mut parts: Vec<(String, bool)> = Vec::new();
            for at in 0..2 + random.below(4) {
                parts.push(((0..1 + random.below(3)).map(|_| ["same\n", "\n", "}\n"][random.below(3)]).collect(), false));
                parts.push((conflict(&format!("c{at}")), true));
            }
            parts.push(("end\n".into(), false));
            let mut result = edit(&parts.iter().map(|(text, _)| text.as_str()).collect::<String>());
            // Every conflict but one is answered by hand, and shared text gets new lines away from that one.
            let conflicts: Vec<usize> = (0..parts.len()).filter(|&at| parts[at].1).collect();
            let chosen = random.below(conflicts.len());
            for (at, (text, is_conflict)) in parts.iter_mut().enumerate() {
                if *is_conflict && at != conflicts[chosen] {
                    *text = format!("answer {at}\nsame\n");
                } else if !*is_conflict && random.below(3) == 0 {
                    *text = if at > conflicts[chosen] { format!("{text}added {at}\n") } else { format!("added {at}\n{text}") };
                }
            }
            result.text = parts.iter().map(|(text, _)| text.as_str()).collect();
            result.set_hunk_choice(chosen, HunkChoice::Theirs);
            parts[conflicts[chosen]].0 = format!("c{chosen} theirs\n");
            assert_eq!(result.text, parts.iter().map(|(text, _)| text.as_str()).collect::<String>(), "round {round}");
        }
    }
}
