//! Undo and redo for text fields.

use crate::git::HunkChoice;

/// A text as it was before or after a change.
#[derive(Clone, Default)]
pub(crate) struct Snapshot {
    pub(crate) text: String,
    /// Missing when a button changed the text.
    pub(crate) cursor: Option<usize>,
    /// What was chosen for each conflict. Empty outside the conflict editor.
    pub(crate) choices: Vec<HunkChoice>,
}

#[derive(Clone, Default)]
pub(crate) struct TextHistory {
    past: Vec<Snapshot>,
    undone: Vec<Snapshot>,
    /// The text after the last known change. Anything else was set by the app, and older steps no longer fit.
    shown: String,
}

impl TextHistory {
    /// Remembers a change. `step` is false while text is being composed, which counts as one step.
    pub(crate) fn record(&mut self, before: Snapshot, after: &str, step: bool) {
        if before.text != self.shown {
            self.past.clear();
        }
        self.undone.clear();
        if step {
            self.past.push(before);
            self.limit();
        } else if self.past.last().is_some_and(|last| last.text == after) {
            // The composition was cancelled, so there is nothing to undo.
            self.past.pop();
        }
        self.shown = after.to_owned();
    }

    /// Goes one step back or forward from the current text.
    pub(crate) fn step(&mut self, now: Snapshot, redo: bool) -> Option<Snapshot> {
        if now.text != self.shown {
            *self = Self::default();
            return None;
        }
        let (from, to) = if redo { (&mut self.undone, &mut self.past) } else { (&mut self.past, &mut self.undone) };
        let target = from.pop()?;
        to.push(now);
        self.shown.clone_from(&target.text);
        Some(target)
    }

    /// Each step holds the whole text, so a long one keeps fewer of them.
    fn limit(&mut self) {
        const MAX_BYTES: usize = 32 << 20;
        let mut bytes = 0;
        let fit = self.past.iter().rev().take(500).take_while(|step| {
            bytes += step.text.len();
            bytes <= MAX_BYTES
        });
        let kept = fit.count().max(self.past.len().min(10));
        self.past.drain(..self.past.len() - kept);
    }
}
