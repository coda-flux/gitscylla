//! Live Git command console ring buffer and filtering.

use super::*;

#[derive(Clone, Debug)]
pub struct GitConsoleEntry {
    pub timestamp: String,
    pub repo_name: String,
    pub command: String,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub duration_ms: u64,
}

const MAX_CONSOLE_ENTRIES: usize = 100;
const MAX_CONSOLE_OUTPUT_BYTES: usize = 3072;

static GIT_CONSOLE: std::sync::OnceLock<std::sync::Mutex<std::collections::VecDeque<GitConsoleEntry>>> =
    std::sync::OnceLock::new();
static GIT_CONSOLE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn console_store() -> &'static std::sync::Mutex<std::collections::VecDeque<GitConsoleEntry>> {
    GIT_CONSOLE.get_or_init(|| std::sync::Mutex::new(std::collections::VecDeque::new()))
}

fn format_now_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

fn format_console_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let truncated = bytes.len() > MAX_CONSOLE_OUTPUT_BYTES;
    let slice = if truncated {
        &bytes[..MAX_CONSOLE_OUTPUT_BYTES]
    } else {
        bytes
    };
    let mut text = String::from_utf8_lossy(slice)
        .replace('\0', " ")
        .trim_end()
        .to_string();
    if truncated {
        text.push_str("\n… [output truncated]");
    }
    text
}

fn format_git_cmdline(args: &[&str]) -> String {
    let mut out = String::from("git");
    for arg in args {
        out.push(' ');
        if arg.is_empty() || !arg.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&byte)) {
            out.push('\'');
            out.push_str(&arg.replace('\'', "'\\''"));
            out.push('\'');
        } else {
            out.push_str(arg);
        }
    }
    out
}

/// Sample commands for the screenshot preview of the Git Console (never runs Git).
pub fn record_sample_console() {
    let samples: [(&[&str], &str, &str, i32, u64); 5] = [
        (&["status", "--porcelain=v2"], "", "", 0, 12),
        (&["fetch", "--all", "--prune"], "", "From origin\n   3f2a1c4..9b7e0d2  main -> origin/main", 0, 640),
        (&["log", "--oneline", "-3"], "9b7e0d2 Update readme\n3f2a1c4 Add sample file\n1a0b9c8 Initial commit", "", 0, 18),
        (&["push", "--", "origin", "main"], "", "error: failed to push some refs (sample)", 1, 410),
        (&["pull", "--ff-only", "--no-rebase"], "Already up to date.", "", 0, 230),
    ];
    for (args, out, err, code, ms) in samples {
        record_console("sample-repo", args, out.as_bytes(), err.as_bytes(), code, ms);
    }
}

pub(super) fn record_console(
    path: &str,
    args: &[&str],
    stdout: &[u8],
    stderr: &[u8],
    exit_code: i32,
    duration_ms: u64,
) {
    let entry = GitConsoleEntry {
        timestamp: format_now_hms(),
        repo_name: name(path),
        command: format_git_cmdline(args),
        stdout: format_console_output(stdout),
        stderr: format_console_output(stderr),
        exit_code,
        duration_ms,
    };
    if let Ok(mut guard) = console_store().lock() {
        if guard.len() >= MAX_CONSOLE_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(entry);
        GIT_CONSOLE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

pub fn console_entries() -> Vec<GitConsoleEntry> {
    console_store()
        .lock()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default()
}

/// Git Console filter: `query` is already lowercased; empty matches everything.
/// "Errors only" keeps commands that exited with a non-zero code.
pub fn console_entry_matches(entry: &GitConsoleEntry, query: &str, errors_only: bool) -> bool {
    if errors_only && entry.exit_code == 0 {
        return false;
    }
    if query.is_empty() {
        return true;
    }
    [&entry.command, &entry.stdout, &entry.stderr, &entry.repo_name]
        .iter()
        .any(|text| text.to_lowercase().contains(query))
}

pub fn console_version() -> u64 {
    GIT_CONSOLE_SEQ.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn clear_console() {
    if let Ok(mut guard) = console_store().lock() {
        guard.clear();
    }
    GIT_CONSOLE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub fn set_selected_ssh_key(path: &str) {
    if let Ok(mut guard) = SELECTED_SSH_KEY.lock() {
        *guard = path.trim().to_string();
    }
}

