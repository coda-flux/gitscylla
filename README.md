# GitScylla

Independent Rust desktop Git client with a GPUI interface. Requires Git on PATH. On macOS, install stable Rust and the Xcode Command Line Tools, then run `cargo build --locked` or `cargo run --locked` from this directory. GPUI compiles its Metal shaders at runtime, so a separate Metal compiler is unnecessary.

## Using Quiet Git

Open an existing repository from Repository → Open, create a new one with Initialize, or Clone from a URL/local source. The opening sample history is explicitly labeled and performs no operations. Select a local branch to open its checkout, merge, rebase and safe deletion commands. Click a commit for its details; click a changed file for its diff. Stage files with +, unstage with -, enter a summary and commit. Remotes use existing system Git credentials; there is no embedded login or credential collection. Pull uses fast-forward-only to avoid an unexpected merge.

The app has no telemetry SDK, analytics, crash reporting, installation ID or background network requests. Remote operations are explicit Git commands. Existing user Git configuration, hooks and credential helpers still apply.

Session paths persist locally in this project's app directory. Preferences can set the author for the current repository. Failed operations preserve commit text and show the full Git error through Details. Select a conflicted file and open the built-in merge editor to edit the result or start from ours/theirs, then save and stage. Unresolved conflict markers block staging from the editor. In an unstaged text diff, use Stage line beside an addition or deletion to stage that line alone. Files without a final newline require whole-file staging when using Stage line. In Hunks view, use Stage hunk or Unstage hunk to move a whole change block into or out of the next commit. When a rebase or cherry-pick pauses, resolve and stage the conflicted files, then click Continue in the working changes panel.

Known gaps: hosted provider integrations, issue trackers, pull requests, team workspaces, interactive rebase, undo/redo, history pagination.

On macOS, `quiet-git --screenshot <absolute-output.png>` opens without taking focus, saves the current GPUI frame as a PNG and exits. Add `--screenshot-diff <full-commit-id> <path>` to capture a committed file comparison from the active repository.

The vendored GPUI 0.2.2 source includes a small Metal frame capture extension. Its Apache 2.0 license is retained.

Visual comparison: click a changed file, then select Diff View to compare Before and After. Insertions and deletions stay aligned with blank rows on the opposite side, actual hunk line numbers, and shared horizontal and vertical scrolling.

The commit panel includes Amend previous commit. Select it to load the latest commit message for editing and include any staged changes in the amend. Uncheck it or finish amending to return to your previous draft.
