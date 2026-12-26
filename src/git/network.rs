//! Stopping a Git command that is waiting for a server, or searching a large repository.

use std::{
    cell::RefCell,
    io::Read,
    process::{Child, Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

/// The error of a command that the user stopped.
pub const CANCELLED: &str = "Cancelled.";

const POLL: Duration = Duration::from_millis(10);
/// How many polls pass between two attempts to stop a command.
const ATTEMPT: u32 = 20;

/// Lets the user stop the network commands or the search of one action.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

thread_local! {
    static CURRENT: RefCell<Option<Cancel>> = const { RefCell::new(None) };
}

impl Cancel {
    pub fn request(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn requested(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Makes the network commands and searches that this thread runs from now on stoppable.
    pub fn watch_this_thread(&self) {
        CURRENT.with(|current| *current.borrow_mut() = Some(self.clone()));
    }
}

/// Runs a network command or a search, stopping it when the user cancels.
pub(super) fn output(cmd: &mut Command, operation: &str) -> Result<Output, String> {
    let Some(cancel) = CURRENT.with(|current| current.borrow().clone()) else {
        return cmd.output().map_err(|error| error.to_string());
    };
    if cancel.requested() {
        return Err(CANCELLED.into());
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let stdout = child.stdout.take().map(read_all);
    let stderr = child.stderr.take().map(read_all);
    let mut polls = 0;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if cancel.requested() {
            if polls % ATTEMPT == 0 {
                stop(&child, operation, polls >= ATTEMPT * 10);
            }
            polls += 1;
        }
        std::thread::sleep(POLL);
    };
    if cancel.requested() && !status.success() {
        // A helper may still hold the pipes, so their text is not waited for.
        return Err(CANCELLED.into());
    }
    let text = |reader: Option<std::thread::JoinHandle<Vec<u8>>>| {
        reader.and_then(|reader| reader.join().ok()).unwrap_or_default()
    };
    Ok(Output { status, stdout: text(stdout), stderr: text(stderr) })
}

fn read_all(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

/// Whether the command only transfers data, so that stopping all of it is safe.
/// The others also change files, and only their transfers may be stopped.
fn only_transfers(operation: &str) -> bool {
    !matches!(operation, "pull" | "submodule")
}

#[cfg(unix)]
fn stop(child: &Child, operation: &str, force: bool) {
    let Ok(list) = Command::new("ps").args(["-A", "-o", "pid=,ppid=,args="]).output() else { return };
    let list = String::from_utf8_lossy(&list.stdout);
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    for pid in processes_to_stop(&list, child.id(), only_transfers(operation)) {
        if let Ok(pid) = libc::pid_t::try_from(pid) {
            // The processes were descendants of our own child a moment ago.
            unsafe { libc::kill(pid, signal) };
        }
    }
}

#[cfg(not(unix))]
fn stop(child: &Child, operation: &str, _force: bool) {
    if only_transfers(operation) {
        let _ = Command::new("taskkill").args(["/PID", &child.id().to_string(), "/T", "/F"]).output();
    }
}

/// The transfer among a command's processes, with everything that it started.
#[cfg(unix)]
fn processes_to_stop(list: &str, command: u32, whole: bool) -> Vec<u32> {
    let processes: Vec<(u32, u32, &str)> = list
        .lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim_start().split_once(' ')?;
            let (parent, args) = rest.trim_start().split_once(' ')?;
            Some((pid.parse().ok()?, parent.parse().ok()?, args.trim_start()))
        })
        .collect();
    let is_transfer = |args: &str| {
        let mut words = args.split_whitespace();
        words.next().is_some_and(|program| program.ends_with("git"))
            && words.next().is_some_and(|name| matches!(name, "fetch" | "clone"))
    };
    let mut found = Vec::new();
    let mut pending = vec![(command, whole)];
    while let Some((process, stopping)) = pending.pop() {
        if stopping {
            found.push(process);
        }
        pending.extend(
            processes
                .iter()
                .filter(|(pid, parent, _)| *parent == process && *pid != process)
                .map(|(pid, _, args)| (*pid, stopping || is_transfer(args))),
        );
    }
    found
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn only_the_transfer_of_a_pull_is_stopped() {
        let list = "    1     0 /sbin/launchd\n   10     1 git -C /r pull --no-rebase\n   11    10 /usr/libexec/git-core/git fetch --update-head-ok\n   12    11 ssh host git-upload-pack\n   20     1 git fetch --all\n";
        let sorted = |command, whole| {
            let mut pids = processes_to_stop(list, command, whole);
            pids.sort_unstable();
            pids
        };
        assert_eq!(sorted(10, false), [11, 12]);
        assert_eq!(sorted(20, true), [20]);
        // Once the files are being merged there is nothing left to stop.
        let merging = "10 1 git -C /r pull\n11 10 git merge FETCH_HEAD\n12 11 git merge-file fetch";
        assert!(processes_to_stop(merging, 10, false).is_empty());
    }

    #[test]
    fn a_stuck_command_stops_at_once() {
        let cancel = Cancel::default();
        cancel.watch_this_thread();
        let other = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            other.request();
        });
        let started = std::time::Instant::now();
        // The inner process keeps the pipes open, like a stuck SSH connection.
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30 & wait"]);
        assert_eq!(output(&mut cmd, "fetch").unwrap_err(), CANCELLED);
        assert!(started.elapsed() < Duration::from_secs(10));
        // Nothing else of the same action starts.
        assert_eq!(output(&mut Command::new("true"), "fetch").unwrap_err(), CANCELLED);
    }

    #[test]
    fn output_is_complete_when_nothing_is_cancelled() {
        Cancel::default().watch_this_thread();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "seq 1 50000; echo problem >&2; exit 3"]);
        let out = output(&mut cmd, "push").unwrap();
        assert_eq!(out.status.code(), Some(3));
        assert!(out.stdout.ends_with(b"\n50000\n"));
        assert_eq!(out.stderr, b"problem\n");
    }
}
