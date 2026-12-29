# GitScylla

GitScylla is a cross-platform desktop Git client for macOS, Linux, and Windows written in Rust. GPUI renders the interface and hardware-accelerated commit graph (Metal on macOS, Vulkan/Blade on Linux, DirectX on Windows). Repository operations use the installed Git executable and respect your Git configuration, hooks, and credential helpers.

![The commit history of a sample project, with its branches, tags and stash, and the details of the selected commit](docs/history.png)

*Follow branches and merges in the graph, and open any commit to see what it changed.*

![A side-by-side diff of an edited file, beside the staged files and the commit message](docs/changes.png)

*Compare changes side by side, stage what you want, and commit.*

## Build and run

Install stable Rust and Git (plus Xcode Command Line Tools on macOS, X11/Wayland and Vulkan dev libraries on Linux, or Visual Studio Build Tools on Windows).

```sh
cargo build --locked
cargo run --locked
cargo test --locked
```

On macOS, run `./bundle_macos.sh` to build a release app bundle and disk image under `target/release/`.

To cross-compile from an Apple Silicon macOS host:
- **Linux (Docker)**: Start Docker and run `./build_linux.sh` (defaults to native Apple Silicon `linux/arm64`; pass `--arch amd64` for `linux/amd64`, or `--debug` for a debug build). Outputs `target/linux-<arch>/<profile>/GitScylla`.
- **Windows (`cargo-xwin`)**: Run `./build_windows.sh` (defaults to `x86_64-pc-windows-msvc` release; pass `--debug` for a debug build). Outputs `target/x86_64-pc-windows-msvc/<profile>/GitScylla.exe`.

The vendored GPUI includes a frame capture extension. To save a PNG of the current workspace, run `cargo run --locked -- --screenshot /absolute/path/to/workspace.png`. Add `--screenshot-diff <full-commit-id> <path>` to capture a committed file comparison.

## Working with a repository

- Open, clone, or initialize a repository from the Repository menu. On first launch, the sample history lets you explore the interface before opening a repository. The app remembers your open repositories and active workspace locally.
- Browse branches, tags, remotes, stashes, and commit history. The commit graph connects commits using Git parent IDs. Select a commit to inspect its message and changed files. File View shows contents, and Diff View supports inline, side-by-side, and hunk layouts.
- Stage whole files, hunks, or individual lines in text diffs. Empty folders can be staged with a `.gitkeep` placeholder. Enter a summary and optional description to commit. Amend previous commit loads the current commit message and restores your previous draft when you cancel or finish.
- Fetch, pull, and push through Git. The toolbar can prompt you to configure an upstream when needed. For conflicts, open the merge editor to edit the result, then save and stage it. The editor checks for unresolved conflict markers. A paused rebase or cherry-pick exposes Continue, Skip commit, and Abort actions.
- Each repository and worktree keeps its own unfinished commit message, also after you quit. It is stored in the repository's private Git folder and is never committed.
- If uncommitted changes stop a checkout, merge, rebase, or pull, choose **Stash, Continue & Restore**. Your changes are stashed, the action runs again, and the changes come back, after you finish or abort if it stops at conflicts.
- Fetching runs beside your other work. A push, pull, clone, or fetch that takes too long can be stopped with **Cancel** in its message.
- The open repository is fetched in the background every 10 minutes. This changes none of your files or branches, never asks for a password, and gives way to your own actions. Change the interval or turn it off under **Preferences → General → Automatic Fetch**.
- **Clean up branches** in the Local section's menu lists local branches that are merged, or whose branch on the server was deleted, and deletes the ones you tick.
- The command palette (⌘P) also commits, stages, merges, rebases, clones, and opens worktrees. Type `merge` or `rebase` and part of a branch name to choose the branch.
- Optional AI features can generate commit and stash messages or explain changes. Choose a provider or coding agent and set its response timeout in Preferences. Hosted requests send the selected context to your configured provider. By default, the size of a diff that is sent follows the context size of the chosen model; you can also set it yourself. If a diff does not fit, a warning says what the AI did not see. Claude Code, Codex and Antigravity can read files but not change them, and run without your MCP servers or web access. GitScylla has no built-in telemetry or crash reporting.
- Select **Ask AI** in the toolbar (⌘⇧A) to ask anything about the open repository, such as where something happens or what changed recently. The AI searches and reads the code until it can answer, and names the files its answer rests on, which open at that line with a click. Ask follow-up questions below the answer. It sees the files Git tracks as they are on disk, your uncommitted changes to them, and earlier commits, but no untracked or ignored files. Old commits can contain secrets that were deleted later. What it opens is sent to the AI service you configure, and **AI Log** shows all of it. Claude Code, Codex and Antigravity read the folder with their own tools, so they can also see its untracked and ignored files.
- When a merge, rebase, cherry-pick, revert or stash stops at conflicts, select **✦ Resolve with AI** above the conflicted files. The AI gets both sides of every conflict, the commit messages, and the changes both sides made elsewhere, and it can ask to read or search other tracked files, or to look at earlier commits of the two sides. The review lists every commit it opened. Old commits can contain secrets that were deleted later. You review each resolution, any follow-up change it suggests outside the conflicts, and its confidence before anything is saved. **Apply & Continue** finishes the operation; if a rebase stops again, the next step is sent to the AI and waits for your review. This sends the relevant code and commit messages to the AI service you configure.
- Connect GitLab, GitHub, or both under **Preferences → Integrations** with a read-only access token, which is kept in the macOS Keychain. You then see the open repository's merge or pull requests, issues, and pipelines or Actions runs with their logs. Launchpad lists your own from both services, and you can browse and clone your repositories. The app never changes anything on either service.
- Open a merge or pull request and select **✦ Explain** for a summary, purpose, how it works, rollout impact, and testing and open questions. The action sends project and request details, comments, commit messages, and file changes to the AI service you configure. Select a local model through the Ollama / Custom option to process the explanation on your device. The explanation opens in its own tab, where you can copy it or open it in a separate window.
- Merge and pull requests, pipelines, workflow runs, and issues open as tabs next to your repository tabs instead of popups. Close them with their × button, a middle-click, or Cmd+W (Ctrl+W on Linux and Windows). AI explanations, reviews and answers also open in a tab, which comes back when you reopen GitScylla. **Past Answers** lists the last 50. They are kept in a file on your computer, and you can delete each one. On macOS and Linux only your user account can read the file; on Windows it has the permissions of your user profile folder.

Session state is stored in `session.json` while the app is still in the `target` folder where it was built. Anywhere else, such as in Applications, the app uses `~/Library/Application Support/GitScylla/session.json`.

## License

GitScylla is available under the [MIT License](LICENSE). The libraries in `vendor` keep their own licenses, which are in their folders: `gpui` (Apache 2.0, changed for GitScylla), `xattr` (MIT or Apache 2.0), and `yoke-derive` (Unicode 3.0).
