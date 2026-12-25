//! What was sent to the AI and what came back, for the AI Log panel.
//! It stays in memory, never holds keys or request headers, and is never written to disk.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const MAX_ENTRIES: usize = 50;
/// The most that is kept of each text. Longer ones keep their end, where the newest part is.
const MAX_TEXT: usize = 48 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Prompt,
    Thinking,
    Reply,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: u64,
    pub time: String,
    pub title: String,
    /// The provider and model.
    pub service: String,
    pub prompt: String,
    pub thinking: String,
    pub reply: String,
    pub error: String,
    pub state: State,
    started: Instant,
    took: Option<Duration>,
}

impl Entry {
    pub fn text(&self, part: Part) -> &str {
        match part {
            Part::Prompt => &self.prompt,
            Part::Thinking => &self.thinking,
            Part::Reply => &self.reply,
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.took.unwrap_or_else(|| self.started.elapsed())
    }

    /// `query` is already in lower case. An empty one matches everything.
    pub fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || [&self.title, &self.service, &self.prompt, &self.thinking, &self.reply, &self.error]
                .iter()
                .any(|text| text.to_lowercase().contains(query))
    }
}

static LOG: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
static VERSION: AtomicU64 = AtomicU64::new(0);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static TITLE: RefCell<String> = const { RefCell::new(String::new()) };
    static CURRENT: Cell<Option<u64>> = const { Cell::new(None) };
}

fn entries_mut() -> MutexGuard<'static, VecDeque<Entry>> {
    LOG.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn keep_end(text: &mut String) {
    // Trimming in larger steps keeps long streams fast.
    if text.len() > MAX_TEXT + MAX_TEXT / 4 {
        let mut start = text.len() - MAX_TEXT;
        while !text.is_char_boundary(start) {
            start += 1;
        }
        text.replace_range(..start, "… [the beginning is not kept]\n");
    }
}

/// Names the requests that this thread makes from now on.
pub fn set_title(title: &str) {
    TITLE.set(title.trim_end_matches(['…', '.']).to_owned());
}

/// The request this thread is making, for a reader on another thread.
pub fn current() -> Option<u64> {
    CURRENT.get()
}

/// Records `request` from start to end.
pub fn record(
    service: String,
    prompt: &str,
    request: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let title = TITLE.with_borrow(|title| if title.is_empty() { "AI request".into() } else { title.clone() });
    let mut prompt = prompt.to_owned();
    keep_end(&mut prompt);
    {
        let mut entries = entries_mut();
        if entries.len() >= MAX_ENTRIES {
            // A request that is still running stays.
            let oldest = entries.iter().position(|entry| entry.state != State::Running).unwrap_or(0);
            entries.remove(oldest);
        }
        entries.push_back(Entry {
            id,
            time: crate::platform::clock_time(),
            title,
            service,
            prompt,
            thinking: String::new(),
            reply: String::new(),
            error: String::new(),
            state: State::Running,
            started: Instant::now(),
            took: None,
        });
    }
    VERSION.fetch_add(1, Ordering::Relaxed);
    CURRENT.set(Some(id));
    let result = request();
    CURRENT.set(None);
    update(Some(id), |entry| {
        entry.took = Some(entry.started.elapsed());
        match &result {
            Ok(reply) => {
                entry.state = State::Done;
                entry.reply = reply.clone();
                keep_end(&mut entry.reply);
            }
            Err(error) => {
                entry.state = if error == crate::ai::CANCELLED { State::Cancelled } else { State::Failed };
                entry.error = error.clone();
            }
        }
    });
    result
}

fn update(id: Option<u64>, change: impl FnOnce(&mut Entry)) {
    let Some(id) = id else { return };
    if let Some(entry) = entries_mut().iter_mut().rev().find(|entry| entry.id == id) {
        change(entry);
        VERSION.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn add_thinking(id: Option<u64>, text: &str) {
    update(id, |entry| {
        entry.thinking.push_str(text);
        keep_end(&mut entry.thinking);
    });
}

pub fn add_reply(id: Option<u64>, text: &str) {
    update(id, |entry| {
        entry.reply.push_str(text);
        keep_end(&mut entry.reply);
    });
}

pub fn count() -> usize {
    entries_mut().len()
}

pub fn entries() -> Vec<Entry> {
    entries_mut().iter().cloned().collect()
}

/// Changes with every addition, and each second while a request runs.
pub fn version() -> (u64, u64) {
    let running = entries_mut()
        .iter()
        .filter(|entry| entry.state == State::Running)
        .map(|entry| entry.elapsed().as_secs() + 1)
        .sum();
    (VERSION.load(Ordering::Relaxed), running)
}

/// Removes every finished request.
pub fn clear() {
    entries_mut().retain(|entry| entry.state == State::Running);
    VERSION.fetch_add(1, Ordering::Relaxed);
}

/// Tests share one log, so those that clear it or fill it take turns with those that read it.
#[cfg(test)]
pub(crate) fn test_turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
