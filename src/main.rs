mod agy;
mod ai;
mod ai_limits;
mod ai_answers;
mod ai_ask;
mod ai_log;
mod ai_merge;
mod app;
mod fonts;
mod git;
mod git_host;
mod github;
mod gitlab;
mod icons;
mod menu;
mod panels;
mod platform;
mod review;
mod syntax;
mod terminal;
mod text_history;
mod session_load;
#[cfg(test)]
mod test_server;
mod ui_metrics;
mod watch;
mod workspace;

pub(crate) use fonts::{
    code_font, collect_user_fonts, graph_font, set_render_fonts, terminal_font, ui_font,
    UiFontRole,
};
pub(crate) use ui_metrics::{UiMetricKey, UiMetrics};

use git_host::{GitHost, Listing};

type GitLabDetectRx = mpsc::Receiver<(
    String,
    gitlab::DetectedRemote,
    Result<gitlab::GitLabProject, String>,
)>;
type GitLabMrListRx = mpsc::Receiver<(String, Result<Listing<gitlab::GitLabMergeRequest>, String>)>;
/// The project a request was for. The two services can use the same number for different projects.
type ProjectKey = (GitHost, git_host::ProjectRef);
type GitLabMrDetailRx = mpsc::Receiver<(ProjectKey, u64, Result<gitlab::GitLabMrDetail, String>)>;
/// The list, and the pipeline of the open tab when it runs but is not in the list.
type GitLabPipelinesRx =
    mpsc::Receiver<(String, Result<Listing<gitlab::GitLabPipeline>, String>, Option<gitlab::GitLabPipeline>)>;
type GitLabPipelineJobsRx =
    mpsc::Receiver<(ProjectKey, u64, bool, Result<Vec<gitlab::GitLabJob>, String>)>;
type GitLabJobLogRx = mpsc::Receiver<(ProjectKey, u64, Result<String, String>)>;
type GitLabIssuesRx =
    mpsc::Receiver<(String, &'static str, Result<Listing<gitlab::GitLabIssue>, String>)>;
type GitLabIssueDetailRx = mpsc::Receiver<(ProjectKey, u64, Result<gitlab::GitLabIssueDetail, String>)>;
type GitLabBrowseRx = mpsc::Receiver<Result<Listing<gitlab::GitLabProject>, String>>;
/// The items that loaded, and what went wrong with any service that failed.
type LaunchpadDataRx = mpsc::Receiver<(Option<gitlab::GitLabLaunchpadData>, Option<String>)>;
type LaunchpadDiscussionsRx =
    mpsc::Receiver<(String, Result<Vec<gitlab::GitLabDiscussion>, String>)>;
type LaunchpadCloneUrlRx = mpsc::Receiver<(String, Result<String, String>)>;
/// Commit ID with Git's signature status letter and signer name.
type CommitSignature = (String, String, String);
type BgSyncRx = mpsc::Receiver<(String, String, Option<git::Repo>)>;
use gpui::{
    point, px, size, AppContext, Application, Bounds, Context, FocusHandle, ScrollHandle,
    WindowBounds, WindowOptions,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::mpsc,
    time::Duration,
};
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
enum DiffLayout {
    #[default]
    Split,
    Inline,
    Hunks,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PullMode {
    FetchAll,
    #[default]
    PullMerge,
    PullFfOnly,
    PullRebase,
}

impl PullMode {
    pub(crate) const ALL: [Self; 4] = [
        Self::FetchAll,
        Self::PullMerge,
        Self::PullFfOnly,
        Self::PullRebase,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::FetchAll => "Fetch All",
            Self::PullMerge => "Pull (fast-forward if possible)",
            Self::PullFfOnly => "Pull (fast-forward only)",
            Self::PullRebase => "Pull (rebase)",
        }
    }

    pub(crate) fn toolbar_label(self) -> &'static str {
        match self {
            Self::FetchAll => "Fetch",
            Self::PullMerge | Self::PullFfOnly | Self::PullRebase => "Pull",
        }
    }

    pub(crate) fn action_name(self) -> &'static str {
        match self {
            Self::FetchAll => "Fetch All",
            Self::PullMerge => "Pull",
            Self::PullFfOnly => "Pull (ff-only)",
            Self::PullRebase => "Pull (rebase)",
        }
    }

    pub(crate) fn args(self, auto_prune: bool) -> Vec<&'static str> {
        match self {
            Self::FetchAll => {
                if auto_prune {
                    vec!["fetch", "--all", "--prune"]
                } else {
                    vec!["fetch", "--all", "--no-prune"]
                }
            }
            Self::PullMerge => vec!["pull", "--no-rebase"],
            Self::PullFfOnly => vec!["pull", "--ff-only", "--no-rebase"],
            Self::PullRebase => vec!["pull", "--rebase"],
        }
    }
}

fn format_local_hm() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mins = (secs / 60) % (24 * 60);
    format!("{:02}:{:02} UTC", mins / 60, mins % 60)
}

/// Returns `(refresh_repo_summaries, refresh_open_repo)` for a manual Refresh request.
fn refresh_plan(active_tab: &str, has_real_repo: bool) -> (bool, bool) {
    let on_repo_mgmt = active_tab == "Repository Management";
    (on_repo_mgmt, has_real_repo)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RefreshDiffAction {
    ReloadCurrent,
    AdvanceNext,
    Clear,
}

fn refresh_diff_action(
    label: &str,
    same_repo_refresh: bool,
    was_wip_diff: bool,
    editor_matches_file: bool,
    file_still_in_group: bool,
) -> RefreshDiffAction {
    let is_staging_action = matches!(
        label,
        "Stage file"
            | "Unstage file"
            | "Discard file"
            | "Stage this line"
            | "Unstage this line"
            | "Stage selected lines"
            | "Unstage Selection"
            | "Discard this line"
            | "Discard Selection"
            | "Stage Hunk"
            | "Unstage Hunk"
            | "Discard Hunk"
    );
    let preserve_diff = was_wip_diff && (is_staging_action || same_repo_refresh);
    let keep_current_diff =
        preserve_diff && ((same_repo_refresh && editor_matches_file) || file_still_in_group);
    if keep_current_diff {
        RefreshDiffAction::ReloadCurrent
    } else if preserve_diff && !same_repo_refresh {
        RefreshDiffAction::AdvanceNext
    } else {
        RefreshDiffAction::Clear
    }
}

struct RemappedSelection {
    selected: Option<usize>,
    compared: Option<usize>,
    selected_stash: Option<(String, git::Commit)>,
    lost_selection: bool,
    lost_comparison: bool,
    lost_stash: bool,
}

fn remap_selection_for_refresh(
    old_commits: &[git::Commit],
    new_commits: &[git::Commit],
    new_stash_ids: &[String],
    old_selected: Option<usize>,
    old_compared: Option<usize>,
    old_stash: Option<&(String, git::Commit)>,
) -> RemappedSelection {
    let remap = |index: Option<usize>| {
        let id = &old_commits.get(index?)?.id;
        new_commits.iter().position(|commit| &commit.id == id)
    };
    let selected = remap(old_selected);
    let compared = remap(old_compared);
    let selected_stash = old_stash.and_then(|(_, commit)| {
        new_stash_ids
            .iter()
            .position(|id| id == &commit.id)
            .map(|idx| (format!("stash@{{{idx}}}"), commit.clone()))
    });
    RemappedSelection {
        selected,
        compared,
        lost_selection: old_selected.is_some() && selected.is_none(),
        lost_comparison: old_compared.is_some() && compared.is_none(),
        lost_stash: old_stash.is_some() && selected_stash.is_none(),
        selected_stash,
    }
}

/// Delay before the first repository check after opening or an app action.
const BASELINE_DELAY: Duration = Duration::from_millis(1500);
/// Timed check interval used only when the OS cannot deliver file events.
const FALLBACK_POLL: Duration = Duration::from_secs(5);
const SYNC_RETRY_MIN: Duration = Duration::from_millis(1500);
const SYNC_RETRY_MAX: Duration = Duration::from_secs(60);

fn default_true() -> bool {
    true
}

/// Off in tests, where a fetch would start at a random moment.
fn default_auto_fetch() -> u32 {
    if cfg!(test) { 0 } else { 10 }
}
fn default_branch() -> String {
    "main".into()
}
fn default_initial_commits() -> usize {
    2000
}
fn default_shell() -> String {
    platform::default_shell()
}
fn default_tab_size() -> usize {
    4
}
fn default_zoom() -> u16 {
    100
}
fn default_editor() -> String {
    "Default".into()
}
fn default_ext_terminal() -> String {
    "Terminal".into()
}
fn default_merge_tool() -> String {
    "Git Config Default".into()
}
fn default_diff_tool() -> String {
    "<Use Merge Tool>".into()
}
pub(crate) fn clone_repo_folder_name(source: &str) -> String {
    let trimmed = source.trim().trim_end_matches('/');
    let last = trimmed
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("")
        .trim_end_matches(".git")
        .trim();
    if last.is_empty() {
        "repository".into()
    } else {
        last.into()
    }
}
pub(crate) fn git_difftool_name(tool: &str) -> Option<&'static str> {
    match tool {
        "Visual Studio Code" => Some("vscode"),
        "KDiff3" => Some("kdiff3"),
        "Beyond Compare" => Some("bc"),
        "Meld" => Some("meld"),
        "Kaleidoscope" => Some("ksdiff"),
        "P4Merge" => Some("p4merge"),
        _ => None,
    }
}
fn default_diff_context() -> usize {
    3
}
fn default_sidebar_w() -> f32 {
    207.0
}
fn default_inspector_w() -> f32 {
    390.0
}
fn default_terminal_h() -> f32 {
    244.0
}
fn default_activity_h() -> f32 {
    170.0
}
fn default_ref_col_w() -> f32 {
    156.0
}
fn default_author_col_w() -> f32 {
    120.0
}
fn default_date_col_w() -> f32 {
    136.0
}
fn default_sha_col_w() -> f32 {
    72.0
}
fn default_pipeline_col_w() -> f32 {
    96.0
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum GraphColumn {
    Ref,
    Graph,
    Message,
    Pipeline,
    Author,
    Date,
    Sha,
}
impl GraphColumn {
    pub(crate) const DEFAULT_ORDER: [Self; 7] = [
        Self::Ref,
        Self::Graph,
        Self::Message,
        Self::Pipeline,
        Self::Author,
        Self::Date,
        Self::Sha,
    ];
    pub(crate) fn header_label(self) -> &'static str {
        match self {
            Self::Ref => "BRANCH / TAG",
            Self::Graph => "GRAPH",
            Self::Message => "COMMIT MESSAGE",
            Self::Pipeline => "PIPELINE",
            Self::Author => "AUTHOR",
            Self::Date => "DATE",
            Self::Sha => "SHA",
        }
    }
    pub(crate) fn resize_id(self) -> &'static str {
        match self {
            Self::Ref => "resize-col-ref",
            Self::Graph => "resize-col-graph",
            Self::Message => "resize-col-msg",
            Self::Pipeline => "resize-col-pipeline",
            Self::Author => "resize-col-author",
            Self::Date => "resize-col-date",
            Self::Sha => "resize-col-sha",
        }
    }
    pub(crate) fn header_id(self) -> &'static str {
        match self {
            Self::Ref => "hdr-col-ref",
            Self::Graph => "hdr-col-graph",
            Self::Message => "hdr-col-msg",
            Self::Pipeline => "hdr-col-pipeline",
            Self::Author => "hdr-col-author",
            Self::Date => "hdr-col-date",
            Self::Sha => "hdr-col-sha",
        }
    }
}
pub(crate) fn default_graph_col_order() -> Vec<GraphColumn> {
    GraphColumn::DEFAULT_ORDER.to_vec()
}
pub(crate) fn normalized_graph_columns(order: &[GraphColumn]) -> Vec<GraphColumn> {
    let mut out = Vec::with_capacity(GraphColumn::DEFAULT_ORDER.len());
    for &c in order {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    for c in GraphColumn::DEFAULT_ORDER {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}
fn default_prefs_sidebar_w() -> f32 {
    230.0
}
fn default_ai_result_w() -> f32 {
    720.0
}
fn default_commit_box_h() -> f32 {
    142.0
}
fn default_unstaged_h() -> f32 {
    200.0
}
fn default_staged_h() -> f32 {
    160.0
}

#[derive(Clone, Debug)]
pub(crate) struct RefContextMenu {
    pub(crate) kind: &'static str,
    pub(crate) value: String,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct TabContextMenu {
    pub(crate) path: String,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HoveredTab {
    RepositoryManagement,
    Launchpad,
    Repo(String),
    NewTab,
    Toolbar(&'static str),
}

#[derive(Clone, Debug)]
pub(crate) struct FileContextMenu {
    pub(crate) path: String,
    pub(crate) staged: bool,
    pub(crate) untracked: bool,
    pub(crate) commit_sha: Option<String>,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct FileHistoryState {
    pub(crate) entries: Vec<git::FileHistoryEntry>,
    pub(crate) selected_idx: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PendingPick {
    OpenRepo,
    InitRepo,
    CloneDest,
    WorktreeParent,
    ApplyPatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResizeTarget {
    Sidebar,
    Inspector,
    Terminal,
    Activity,
    GraphCol(GraphColumn, bool),
    PrefsSidebar,
    CommitBox,
    UnstagedFiles,
    StagedFiles,
    MergeOutput,
    /// The AI result column. `true` is its left edge.
    AiResult(bool),
    SidebarSection(&'static str, Option<&'static str>),
}

#[derive(Clone, Debug)]
pub(crate) struct ActivityEntry {
    pub(crate) label: String,
    pub(crate) command: String,
    pub(crate) detail: String,
    pub(crate) is_error: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct RebaseStep {
    pub(crate) action: &'static str,
    pub(crate) sha: String,
    pub(crate) subject: String,
    pub(crate) new_message: String,
}

/// The file, line number and text of each match.
type GrepResults = Vec<(String, usize, String)>;

/// A running search, which is stopped when this is dropped.
struct GrepSearch {
    query: String,
    rx: mpsc::Receiver<Result<GrepResults, String>>,
    cancel: git::Cancel,
}

impl Drop for GrepSearch {
    fn drop(&mut self) {
        self.cancel.request();
    }
}

struct PendingHistory {
    owner: ShownChanges,
    file: String,
    /// The commit to show, if not the latest.
    jump: Option<String>,
    rx: mpsc::Receiver<Result<Vec<git::FileHistoryEntry>, String>>,
}

/// Runs something that is usually quick, but can take seconds in a very large repository. The answer
/// is waited for only briefly, so that most appear without a message in between.
fn soon<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> Result<T, mpsc::Receiver<T>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(run()));
    rx.recv_timeout(Duration::from_millis(if cfg!(test) { 10_000 } else { 100 })).map_err(|_| rx)
}

/// The added and removed lines of each file.
type LineCounts = HashMap<String, (usize, usize)>;
type ShownChanges = (String, Option<String>, Option<String>, Option<String>);

#[derive(Clone, Debug)]
pub(crate) struct InteractiveRebaseState {
    root: String,
    target: (Option<String>, Option<String>),
    pub(crate) base: String,
    pub(crate) merges: String,
    pub(crate) steps: Vec<RebaseStep>,
}

#[derive(Clone, Debug)]
pub(crate) struct CommitContextMenu {
    pub(crate) commit_index: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) reset_submenu: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct DiffLineContextMenu {
    pub(crate) targets: Vec<usize>,
    pub(crate) is_multi: bool,
    pub(crate) reverse: bool,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpstreamPromptIntent {
    Push,
    ForcePush,
    Pull(PullMode),
    SetUpstreamOnly,
}

#[derive(Clone, Debug)]
pub(crate) enum ToolbarPrompt {
    NoRemote {
        op: &'static str,
    },
    SetUpstream {
        local_branch: String,
        remote: String,
        remote_dropdown_open: bool,
        intent: UpstreamPromptIntent,
        error: Option<String>,
    },
    PushRejected {
        branch: String,
        remote: Option<String>,
        remote_branch: Option<String>,
        stale_lease: bool,
    },
}

fn is_non_fast_forward_push_error(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("non-fast-forward")
        || lower.contains("fetch first")
        || lower.contains("stale info")
        || (lower.contains("[rejected]") && lower.contains("failed to push some refs"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToastVariant {
    Success,
    Error,
    Info,
    Warning,
    Loading,
}

#[derive(Clone, Debug)]
pub(crate) struct AiSuggestion {
    pub(crate) toast_id: u64,
    root: String,
    message: AiMessage,
}

/// A message that the AI wrote while the user was writing one too.
#[derive(Clone, Debug)]
pub(crate) enum AiMessage {
    Commit(String, String),
    Stash(String),
}

#[derive(Clone, Debug)]
pub(crate) struct ToastNotification {
    pub(crate) id: u64,
    pub(crate) variant: ToastVariant,
    pub(crate) title: String,
    pub(crate) content: String,
    pub(crate) created_at: std::time::Instant,
    pub(crate) duration_ms: u64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Preferences {
    #[serde(default)]
    skip_confirmations: std::collections::BTreeSet<String>,
    #[serde(default = "default_true")]
    pub(crate) auto_prune: bool,
    /// 0 turns automatic fetching off.
    #[serde(default = "default_auto_fetch")]
    pub(crate) auto_fetch_minutes: u32,
    #[serde(default = "default_true")]
    pub(crate) auto_update_submodules: bool,
    #[serde(default = "default_branch")]
    pub(crate) default_branch_name: String,
    #[serde(default)]
    pub(crate) show_all_commits: bool,
    #[serde(default = "default_true")]
    pub(crate) show_commit_descriptions: bool,
    #[serde(default = "default_initial_commits")]
    pub(crate) initial_commits: usize,
    #[serde(default = "default_true")]
    pub(crate) lazy_load_commits: bool,
    #[serde(default = "default_true")]
    pub(crate) remember_tabs: bool,
    #[serde(default = "default_true")]
    pub(crate) show_wip_summary: bool,
    #[serde(default = "default_shell")]
    pub(crate) terminal_shell: String,
    #[serde(default)]
    pub(crate) word_wrap: bool,
    #[serde(default = "default_true")]
    pub(crate) show_minimap: bool,
    #[serde(default = "default_true")]
    pub(crate) show_line_numbers: bool,
    #[serde(default = "default_true")]
    pub(crate) syntax_highlighting: bool,
    #[serde(default = "default_tab_size")]
    pub(crate) tab_size: usize,
    #[serde(default)]
    pub(crate) extended_logging: bool,
    #[serde(default = "default_zoom")]
    pub(crate) zoom_percent: u16,
    #[serde(default = "default_true")]
    pub(crate) show_col_ref: bool,
    #[serde(default)]
    pub(crate) show_col_author: bool,
    #[serde(default)]
    pub(crate) show_col_date: bool,
    #[serde(default)]
    pub(crate) show_col_sha: bool,
    #[serde(default = "default_editor")]
    pub(crate) external_editor: String,
    #[serde(default = "default_ext_terminal")]
    pub(crate) external_terminal: String,
    #[serde(default = "default_merge_tool")]
    pub(crate) external_merge_tool: String,
    #[serde(default = "default_diff_tool")]
    pub(crate) external_diff_tool: String,
    #[serde(default)]
    pub(crate) show_ignored_files: bool,
    #[serde(default)]
    pub(crate) delete_orig_files: bool,
    #[serde(default = "default_diff_context")]
    pub(crate) diff_context_lines: usize,
    #[serde(default = "default_sidebar_w")]
    pub(crate) sidebar_width: f32,
    #[serde(default = "default_inspector_w")]
    pub(crate) inspector_width: f32,
    #[serde(default = "default_terminal_h")]
    pub(crate) terminal_height: f32,
    #[serde(default = "default_true")]
    pub(crate) git_console_autoscroll: bool,
    #[serde(default = "default_activity_h")]
    pub(crate) activity_height: f32,
    #[serde(default = "default_ref_col_w")]
    pub(crate) ref_col_width: f32,
    #[serde(default)]
    pub(crate) graph_col_width: f32,
    #[serde(default = "default_author_col_w")]
    pub(crate) author_col_width: f32,
    #[serde(default = "default_date_col_w")]
    pub(crate) date_col_width: f32,
    #[serde(default = "default_sha_col_w")]
    pub(crate) sha_col_width: f32,
    #[serde(default = "default_pipeline_col_w")]
    pub(crate) pipeline_col_width: f32,
    #[serde(default = "default_true")]
    pub(crate) show_col_pipeline: bool,
    #[serde(default = "default_graph_col_order")]
    pub(crate) graph_col_order: Vec<GraphColumn>,
    #[serde(default = "default_prefs_sidebar_w")]
    pub(crate) prefs_sidebar_width: f32,
    #[serde(default = "default_ai_result_w")]
    pub(crate) ai_result_width: f32,
    #[serde(default = "default_commit_box_h")]
    pub(crate) commit_box_height: f32,
    #[serde(default = "default_unstaged_h")]
    pub(crate) unstaged_height: f32,
    #[serde(default = "default_staged_h")]
    pub(crate) staged_height: f32,
    #[serde(default)]
    pub(crate) ssh_key_path: String,
    #[serde(default)]
    pub(crate) ai: ai::AiConfig,
    #[serde(default)]
    pub(crate) gitlab: gitlab::GitLabConfig,
    #[serde(default = "gitlab::GitLabConfig::github")]
    pub(crate) github: gitlab::GitLabConfig,
    #[serde(default)]
    pub(crate) ui_metrics: UiMetrics,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            skip_confirmations: Default::default(),
            auto_prune: true,
            auto_fetch_minutes: default_auto_fetch(),
            auto_update_submodules: true,
            default_branch_name: default_branch(),
            show_all_commits: false,
            show_commit_descriptions: true,
            initial_commits: default_initial_commits(),
            lazy_load_commits: true,
            remember_tabs: true,
            show_wip_summary: true,
            terminal_shell: default_shell(),
            word_wrap: false,
            show_minimap: true,
            show_line_numbers: true,
            syntax_highlighting: true,
            tab_size: default_tab_size(),
            extended_logging: false,
            zoom_percent: default_zoom(),
            show_col_ref: true,
            show_col_author: false,
            show_col_date: false,
            show_col_sha: false,
            external_editor: default_editor(),
            external_terminal: default_ext_terminal(),
            external_merge_tool: default_merge_tool(),
            external_diff_tool: default_diff_tool(),
            show_ignored_files: false,
            delete_orig_files: false,
            diff_context_lines: default_diff_context(),
            sidebar_width: default_sidebar_w(),
            inspector_width: default_inspector_w(),
            terminal_height: default_terminal_h(),
            git_console_autoscroll: true,
            activity_height: default_activity_h(),
            ref_col_width: default_ref_col_w(),
            graph_col_width: 0.0,
            author_col_width: default_author_col_w(),
            date_col_width: default_date_col_w(),
            sha_col_width: default_sha_col_w(),
            pipeline_col_width: default_pipeline_col_w(),
            show_col_pipeline: true,
            graph_col_order: default_graph_col_order(),
            prefs_sidebar_width: default_prefs_sidebar_w(),
            ai_result_width: default_ai_result_w(),
            commit_box_height: default_commit_box_h(),
            unstaged_height: default_unstaged_h(),
            staged_height: default_staged_h(),
            ssh_key_path: String::new(),
            ai: ai::AiConfig::default(),
            gitlab: gitlab::GitLabConfig::default(),
            github: gitlab::GitLabConfig::github(),
            ui_metrics: UiMetrics::default(),
        }
    }
}

impl Preferences {
    pub(crate) fn host(&self, host: GitHost) -> &gitlab::GitLabConfig {
        match host {
            GitHost::GitLab => &self.gitlab,
            GitHost::GitHub => &self.github,
        }
    }

    pub(crate) fn host_mut(&mut self, host: GitHost) -> &mut gitlab::GitLabConfig {
        match host {
            GitHost::GitLab => &mut self.gitlab,
            GitHost::GitHub => &mut self.github,
        }
    }

    /// Runs once for tokens that an earlier version kept by host name. Says whether the settings
    /// changed, so that they are saved and this does not run again.
    fn give_tokens_own_entries(&mut self) -> bool {
        let mut changed = false;
        for host in GitHost::ALL {
            let config = self.host_mut(host);
            if !config.own_token_entry && gitlab::move_old_token(host, &config.server_url).is_ok() {
                config.own_token_entry = true;
                changed = true;
            }
        }
        changed
    }
}

/// Document tabs open next to the repository tabs (merge requests, pipelines,
/// issues and AI results open here instead of in floating popups).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DocTab {
    GitLabMr,
    GitLabPipeline,
    GitLabIssue,
    AiResult,
}

impl DocTab {
    pub(crate) const ALL: [DocTab; 4] = [
        DocTab::GitLabMr,
        DocTab::GitLabPipeline,
        DocTab::GitLabIssue,
        DocTab::AiResult,
    ];

    pub(crate) fn key(self) -> &'static str {
        match self {
            DocTab::GitLabMr => "doc:gitlab-mr",
            DocTab::GitLabPipeline => "doc:gitlab-pipeline",
            DocTab::GitLabIssue => "doc:gitlab-issue",
            DocTab::AiResult => "doc:ai-result",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum WorkspaceTab {
    Repo(String),
    Document(DocTab),
}

/// Who a token belongs to, as found by a connection test.
#[derive(Clone)]
struct TestedUser {
    server_url: String,
    token: String,
    username: String,
    name: Option<String>,
}

/// What the window knows about the account on one service.
#[derive(Default)]
struct HostAccount {
    token_input: String,
    has_saved_token: bool,
    keychain_checked_url: String,
    show_token: bool,
    testing: bool,
    test_status: Option<(bool, String)>,
    /// Server, username, and display name.
    last_tested_user: Option<TestedUser>,
    /// The server that was asked who you are, and its answer.
    user_rx: Option<mpsc::Receiver<(String, Result<gitlab::GitLabUser, String>)>>,
    browse_projects: Listing<gitlab::GitLabProject>,
    browse_loading: bool,
    browse_error: Option<String>,
    browse_loaded: bool,
    /// What the loaded repositories were searched for.
    browse_search: String,
    browse_rx: Option<GitLabBrowseRx>,
}

#[derive(Debug)]
pub(crate) struct GitLabMrViewerState {
    pub(crate) project: git_host::ProjectRef,
    pub(crate) mr: gitlab::GitLabMergeRequest,
    pub(crate) loading: bool,
    pub(crate) detail: Option<gitlab::GitLabMrDetail>,
    pub(crate) error: Option<String>,
    pub(crate) active_tab: &'static str,
    pub(crate) changes: Option<std::rc::Rc<Listing<gitlab::GitLabMrChange>>>,
    /// How many rows to show of a file, by its place in the changes, once more were asked for.
    pub(crate) shown_rows: HashMap<usize, usize>,
    pub(crate) change_list: panels::ChangeList,
    pub(crate) changes_error: Option<String>,
    pub(crate) changes_rx: Option<mpsc::Receiver<Result<Listing<gitlab::GitLabMrChange>, String>>>,
    /// What an AI request loaded, so that the tab shows what the AI saw.
    pub(crate) ai_rx: Option<mpsc::Receiver<LoadedRequest>>,
    pub(crate) overview_list: panels::LongList,
}

pub(crate) type LoadedRequest = (gitlab::GitLabMrDetail, Listing<gitlab::GitLabMrChange>);

impl GitLabMrViewerState {
    pub(crate) fn show_detail(&mut self, detail: gitlab::GitLabMrDetail) {
        self.mr = detail.mr.clone();
        self.detail = Some(detail);
        self.error = None;
    }

    pub(crate) fn show_changes(&mut self, changes: Listing<gitlab::GitLabMrChange>) {
        self.changes_error = None;
        if self.changes.as_ref().is_some_and(|old| old[..] == changes[..] && old.cut == changes.cut) {
            return;
        }
        // These go by the place of a file, which may be another file now.
        self.shown_rows.clear();
        self.changes = Some(std::rc::Rc::new(changes));
    }
}

#[derive(Clone, Debug)]
pub(crate) struct GitLabPipelineViewerState {
    pub(crate) pipeline: gitlab::GitLabPipeline,
    pub(crate) loading_jobs: bool,
    final_jobs_loaded: bool,
    pub(crate) jobs: Vec<gitlab::GitLabJob>,
    pub(crate) jobs_error: Option<String>,
    pub(crate) selected_job: Option<gitlab::GitLabJob>,
    pub(crate) loading_log: bool,
    pub(crate) log_lines: Option<Vec<String>>,
    pub(crate) log_list: panels::LongList,
    pub(crate) log_error: Option<String>,
}

#[derive(Clone, Debug)]
struct GitLabRefreshProgress {
    toast_id: u64,
    mrs_done: bool,
    pipelines_done: bool,
    issues_done: bool,
    error: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct GitLabIssueViewerState {
    pub(crate) project: git_host::ProjectRef,
    pub(crate) issue: gitlab::GitLabIssue,
    pub(crate) loading: bool,
    pub(crate) detail: Option<gitlab::GitLabIssueDetail>,
    pub(crate) error: Option<String>,
    pub(crate) list: panels::LongList,
}

#[derive(Clone, Debug)]
pub(crate) struct UndoEntry {
    pub(crate) label: String,
    pub(crate) prev_head: String,
    pub(crate) prev_branch: String,
    pub(crate) after_head: String,
    pub(crate) after_branch: String,
    /// What the action replaced and what it left, where a move to another commit is not enough.
    pub(crate) saved: Option<(git::Saved, git::Saved)>,
}

fn deserialize_diff_layout<'de, D>(deserializer: D) -> Result<DiffLayout, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum SavedDiffLayout {
        Layout(DiffLayout),
        LegacyInline(bool),
    }

    Ok(match serde::Deserialize::deserialize(deserializer)? {
        SavedDiffLayout::Layout(layout) => layout,
        SavedDiffLayout::LegacyInline(true) => DiffLayout::Inline,
        SavedDiffLayout::LegacyInline(false) => DiffLayout::Split,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedWindowState {
    Windowed,
    Maximized,
    Fullscreen,
}

fn default_window_state() -> SavedWindowState {
    SavedWindowState::Windowed
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct SavedWindowBounds {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default = "default_window_state")]
    state: SavedWindowState,
}

impl SavedWindowBounds {
    fn from_window_bounds(wb: WindowBounds) -> Option<Self> {
        let (state, b) = match wb {
            WindowBounds::Windowed(b) => (SavedWindowState::Windowed, b),
            WindowBounds::Maximized(b) => (SavedWindowState::Maximized, b),
            WindowBounds::Fullscreen(b) => (SavedWindowState::Fullscreen, b),
        };
        let x = f32::from(b.origin.x);
        let y = f32::from(b.origin.y);
        let width = f32::from(b.size.width);
        let height = f32::from(b.size.height);
        if !x.is_finite()
            || !y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width < 100.0
            || height < 100.0
        {
            return None;
        }
        Some(Self {
            x,
            y,
            width,
            height,
            state,
        })
    }

    fn clamped_bounds(&self) -> Bounds<gpui::Pixels> {
        Bounds::new(
            point(px(self.x), px(self.y)),
            size(px(self.width.max(1000.0)), px(self.height.max(650.0))),
        )
    }

    fn intersects_any_display(&self, display_bounds: &[Bounds<gpui::Pixels>]) -> bool {
        if display_bounds.is_empty() {
            return true;
        }
        let b = self.clamped_bounds();
        let left = f32::from(b.origin.x);
        let top = f32::from(b.origin.y);
        let right = left + f32::from(b.size.width);
        let bottom = top + f32::from(b.size.height);
        display_bounds.iter().any(|d| {
            let dl = f32::from(d.origin.x);
            let dt = f32::from(d.origin.y);
            let dr = dl + f32::from(d.size.width);
            let db = dt + f32::from(d.size.height);
            let overlap_w = (right.min(dr) - left.max(dl)).max(0.0);
            let overlap_h = (bottom.min(db) - top.max(dt)).max(0.0);
            overlap_w >= 80.0 && overlap_h >= 60.0
        })
    }

    fn to_window_bounds(self, cx: &gpui::App) -> WindowBounds {
        let displays: Vec<Bounds<gpui::Pixels>> = cx.displays().into_iter().map(|d| d.bounds()).collect();
        let bounds = if self.intersects_any_display(&displays) {
            self.clamped_bounds()
        } else {
            Bounds::centered(
                None,
                size(px(self.width.max(1000.0)), px(self.height.max(650.0))),
                cx,
            )
        };
        match self.state {
            SavedWindowState::Windowed => WindowBounds::Windowed(bounds),
            SavedWindowState::Maximized => WindowBounds::Maximized(bounds),
            SavedWindowState::Fullscreen => WindowBounds::Fullscreen(bounds),
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize, Default)]
struct Session {
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    active: String,
    #[serde(default)]
    open_tabs: Vec<String>,
    #[serde(default)]
    favorites: Vec<String>,
    #[serde(
        default,
        alias = "inline_diff",
        deserialize_with = "deserialize_diff_layout"
    )]
    diff_layout: DiffLayout,
    #[serde(default)]
    ignore_whitespace: bool,
    #[serde(default)]
    pull_mode: PullMode,
    #[serde(default)]
    preferences: Preferences,
    #[serde(default)]
    window_bounds: Option<SavedWindowBounds>,
    /// The number of the AI answer in the open tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ai_answer: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    additional_windows: Vec<SavedWorkspaceWindow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    launchpad_pinned: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    launchpad_snoozed: Vec<String>,
    /// Where each repository's new worktrees go, when that is not the usual place.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    worktree_folders: std::collections::BTreeMap<String, String>,
    /// What to tell the user about a settings file that could not be read.
    #[serde(skip)]
    load_problem: Option<String>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct SavedWorkspaceWindow {
    active: String,
    open_tabs: Vec<String>,
    bounds: Option<SavedWindowBounds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ai_answer: Option<u64>,
}

impl SavedWorkspaceWindow {
    fn apply(self, session: &mut Session) {
        session.active = self.active;
        session.open_tabs = self.open_tabs;
        session.window_bounds = self.bounds;
        session.ai_answer = self.ai_answer;
    }
}

impl Session {
    fn write(&self) -> Result<(), String> {
        let settings = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        app::drafts::replace_file(&session_file_path(), &settings)
    }

    fn workspace_window(&self) -> SavedWorkspaceWindow {
        SavedWorkspaceWindow {
            active: self.active.clone(),
            open_tabs: self.open_tabs.clone(),
            bounds: self.window_bounds,
            ai_answer: self.ai_answer,
        }
    }
}
#[derive(Clone, Debug)]
struct RetryContext {
    label: String,
    path: String,
    args: Vec<String>,
    reload: bool,
    load_path: String,
    url_hint: String,
    pull_target: Option<(Option<String>, Option<String>)>,
    pull_upstream: Option<git::PullUpstream>,
}

/// The commit and branch that undo returns to.
fn undo_point(path: &str) -> Option<(String, String)> {
    let branch = git::current_branch(path).unwrap_or_else(|| "Detached HEAD".into());
    git::head_sha(path).map(|sha| (sha, branch))
}

type TaskResult = Result<(String, Result<Option<git::Repo>, String>), String>;

/// Fresh commits for the active branch filters. `None` means the branch is gone.
struct BranchFilterUpdate {
    root: String,
    solo: Option<(String, Option<HashSet<String>>)>,
    pinned: Option<(String, Option<String>)>,
    hidden: Vec<(String, Option<HashSet<String>>)>,
}

struct AmendDraft {
    summary: String,
    description: String,
    target: (Option<String>, Option<String>),
}

fn visible_group_paths(
    files: &[git::File],
    staged: bool,
    filter: &str,
    reverse: bool,
) -> Vec<String> {
    let q = filter.trim().to_lowercase();
    let mut paths: Vec<String> = files
        .iter()
        .filter(|file| {
            let in_group = if staged {
                file.is_staged()
            } else {
                file.is_unstaged()
            };
            in_group && (q.is_empty() || file.path.to_lowercase().contains(&q))
        })
        .map(|file| file.path.clone())
        .collect();
    if reverse {
        paths.reverse();
    }
    paths
}

fn next_diff_file_in_group(
    prev_files: &[git::File],
    next_files: &[git::File],
    current_path: &str,
    staged: bool,
    filter: &str,
    reverse: bool,
) -> Option<String> {
    let next_list = visible_group_paths(next_files, staged, filter, reverse);
    if next_list.is_empty() {
        return None;
    }
    let next_set: HashSet<&str> = next_list.iter().map(String::as_str).collect();
    let prev_list = visible_group_paths(prev_files, staged, filter, reverse);
    if let Some(pos) = prev_list.iter().position(|p| p == current_path) {
        if let Some(after) = prev_list[pos + 1..]
            .iter()
            .find(|p| next_set.contains(p.as_str()))
        {
            return Some(after.clone());
        }
        if let Some(before) = prev_list[..pos]
            .iter()
            .rev()
            .find(|p| next_set.contains(p.as_str()))
        {
            return Some(before.clone());
        }
    }
    next_list.into_iter().next()
}

fn apply_history_result(
    result: TaskResult,
    direction: i8,
    undo_stack: &mut Vec<UndoEntry>,
    redo_stack: &mut Vec<UndoEntry>,
) -> Result<(String, Option<git::Repo>), String> {
    let (output, reload) = result?;
    if direction < 0 {
        redo_stack.extend(undo_stack.pop());
    } else if direction > 0 {
        undo_stack.extend(redo_stack.pop());
    }
    reload.map(|repo| (output, repo))
}

struct Task {
    rx: mpsc::Receiver<TaskResult>,
    label: String,
    command: String,
    history_only: bool,
    undo_before: Option<(String, String)>,
    undo_direction: i8, // 0 = normal, -1 = undo, 1 = redo
    /// Sent before the result, for actions that undo has to put back exactly.
    saved: Option<mpsc::Receiver<(git::Saved, git::Saved)>>,
    retry_ctx: Option<RetryContext>,
    /// The toast that shows the progress of a network action.
    toast: Option<u64>,
    cancel: Option<git::Cancel>,
    /// How to start this again if uncommitted changes were in the way.
    request: Option<app::network::Request>,
    /// Sent before the result, for actions that set changes aside.
    aside: Option<mpsc::Receiver<git::Aside>>,
    /// Composed commits that are being made. They have a result of their own.
    split: Option<app::ai_actions::Split>,
}

impl Task {
    /// Whether this only reads the repository, so that stopping it is harmless.
    fn only_reads(&self) -> bool {
        self.history_only || matches!(self.label.as_str(), "Refresh" | "Reload" | "Reload graph" | "Opening repository")
    }
}

#[derive(Default)]
struct Dialog {
    /// What to start again with the uncommitted changes set aside.
    request: Option<app::network::Request>,
    preview: Option<Result<String,String>>,
    patch: Option<preview::PatchReview>,
    push_args: Vec<String>,
    remote_branch_target: Option<Result<(String, String, String), String>>,
    ref_snapshot: Option<(String, Option<String>)>,
    discard_file_snapshot: Option<Result<git::DiscardFileSnapshot, String>>,
    stash_snapshot: Option<Vec<String>>,
    history_target: Option<(String, Option<String>)>,
    pending_operation: Option<git::PendingOperation>,
    /// The commit a new tag belongs to, whatever is selected later.
    tag_target: Option<String>,
    repository: Option<String>,
    kind: String,
    value: String,
    extra: String,
    /// The file's name in the version to restore, if it was renamed since.
    restore_from: Option<String>,
    stash_staged_only: bool,
    restore_stash_index: bool,
    no_commit: bool,
    merge_mode: u8, // 0 = default, 1 = --no-ff, 2 = --ff-only, 3 = --squash
    shallow_clone: bool,
    sparse_checkout: bool,
    clone_branch: Option<String>,
    clone_source_tab: &'static str,
    clone_repo_search: String,
    worktree: Option<app::worktree_actions::WorktreeForm>,
    /// The worktree holds unsaved work, which Git only deletes when forced to.
    needs_force: bool,
    force: bool,
    clone_selected_project: Option<gitlab::GitLabProject>,
    save_credentials: bool,
    show_password: bool,
}
#[derive(Clone, Debug)]
pub(crate) struct AiComposeState {
    pub(crate) repo_root: String,
    pub(crate) expected_head: Option<String>,
    pub(crate) expected_index_tree: Option<String>,
    pub(crate) committed_deltas: std::collections::HashMap<String, Vec<(isize, isize)>>,
    pub(crate) title: String,
    pub(crate) subtitle: String,
    pub(crate) commits: Vec<ai::ComposedCommit>,
    pub(crate) hunks: Vec<git::DiffHunkUnit>,
    pub(crate) can_apply: bool,
    pub(crate) recompose_head: bool,
    pub(crate) ungrouped_files: Vec<String>,
    /// What the AI did not see.
    pub(crate) warning: Option<String>,
}

struct App {
    repo: git::Repo,
    session: Session,
    selected: Option<usize>,
    compare_commit: Option<usize>,
    selected_stash: Option<(String, git::Commit)>,
    file: String,
    diff: String,
    ref_filter: String,
    draft_before_amend: Option<AmendDraft>,
    /// The summary and description of the commit being made.
    committing: Option<(String, String)>,
    summary: String,
    description: String,
    notice: String,
    error: bool,
    task: Option<Task>,
    /// One entry for each diff tool that is still open.
    external_diffs: Vec<mpsc::Receiver<Result<String, String>>>,
    pending_auth_retry: Option<RetryContext>,
    dialog: Option<Dialog>,
    pending_pick: Option<PendingPick>,
    /// The form of the worktree being created, in case it has to come back.
    pending_worktree: Option<Dialog>,
    removing_worktree: Option<String>,
    picker_active: bool,
    settings: bool,
    identity_name: String,
    identity_email: String,
    shot: Option<String>,
    shot_diff: Option<(String, String)>,
    tab: String,
    commit_files: Vec<String>,
    commit_file_statuses: HashMap<String, char>,
    commit_file_stats: LineCounts,
    /// Line counts that are still being made, and what they are for.
    stats_rx: Option<(ShownChanges, mpsc::Receiver<Result<LineCounts, String>>)>,
    all_commit_files: Option<Vec<String>>,
    show_all_commit_files: bool,
    reverse_file_order: bool,
    unstaged_open: bool,
    staged_open: bool,
    ignored_open: bool,
    staged_diff: bool,
    tree_view: bool,
    collapsed_tree_folders: HashSet<String>,
    file_view: bool,
    file_contents: Option<Result<String, String>>,
    binary_file: Option<git::BinaryFileInfo>,
    file_inspection: Option<(&'static str, Result<String, String>)>,
    file_history_state: Option<FileHistoryState>,
    blame_lines: Option<Result<Vec<git::BlameLine>, String>>,
    /// A blame that is still being read. Until then `blame_lines` is empty.
    blame_rx: Option<mpsc::Receiver<Result<Vec<git::BlameLine>, String>>>,
    /// A file's history that is still being read.
    history_rx: Option<PendingHistory>,
    comparison_hunk: Option<usize>,
    comparison_data: Option<std::rc::Rc<workspace::ComparisonData>>,
    graph_cache: Option<(String, usize, std::rc::Rc<workspace::GraphCache>)>,
    comparison_list: gpui::ListState,
    launchpad_list: panels::LongList,
    /// The comments of the selected request.
    launchpad_request_list: panels::LongList,
    browse_list: panels::LongList,
    clone_list: panels::LongList,
    /// Shows the lines of a whole file or its blame when they wrap.
    wrapped_list: gpui::ListState,
    shown_text: std::cell::RefCell<Option<std::rc::Rc<workspace::ShownText>>>,
    history_scroll: gpui::UniformListScrollHandle,
    file_view_scroll: gpui::UniformListScrollHandle,
    blame_scroll: gpui::UniformListScrollHandle,
    pub(crate) file_minimap_bounds: std::rc::Rc<std::cell::Cell<(f32, f32)>>,
    pub(crate) ai_compose: Option<AiComposeState>,
    pub(crate) ai_merge: app::ai_merge_actions::AiMergeState,
    diff_scroll: ScrollHandle,
    editor_vscroll: ScrollHandle,
    editor_hscroll: ScrollHandle,
    editor_reveal_cursor: std::rc::Rc<std::cell::Cell<bool>>,
    whitespace_diff: Option<Result<String, String>>,
    merge: Option<git::ConflictEdit>,
    merge_list: gpui::ListState,
    merge_output_scroll: ScrollHandle,
    merge_rows: std::cell::RefCell<Option<std::rc::Rc<workspace::MergeRows>>>,
    merge_expand_context: bool,
    merge_wrap_lines: bool,
    merge_show_base: bool,
    file_editor: Option<FileEditState>,
    focus: FocusHandle,
    modal_focus: FocusHandle,
    editing: Option<Field>,
    cursor: usize,
    selection_anchor: usize,
    actions_open: bool,
    branch_menu_open: bool,
    repo_menu_open: bool,
    branch_search: String,
    pull_menu_open: bool,
    pull_btn_bounds: std::rc::Rc<std::cell::Cell<(f32, f32)>>,
    commit_search_open: bool,
    commit_search: String,
    diff_search_open: bool,
    diff_search: String,
    diff_search_match: Option<usize>,
    repo_search: String,
    console_search: String,
    console_errors_only: bool,
    repo_summaries: HashMap<String, git::RepoSummary>,
    summary_checks: app::repo_summaries::SummaryChecks,
    sidebar_collapsed: bool,
    inspector_collapsed: bool,
    sidebar_sections: HashSet<&'static str>,
    sidebar_section_heights: HashMap<&'static str, f32>,
    /// Where each list of the sidebar is: the six kinds of refs, the requests and the issues.
    sidebar_lists: [gpui::UniformListScrollHandle; 8],
    sidebar_resize_next_initial: f32,
    repo_mgmt_sections: HashSet<&'static str>,
    prefs_section: &'static str,
    prefs_initial_commits_text: String,
    prefs_ai_timeout_text: String,
    prefs_ai_max_tokens_text: String,
    prefs_ai_max_prompt_text: String,
    git_version: String,
    undo_stack: Vec<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    terminal_open: bool,
    bottom_tab: BottomTab,
    last_console_version: u64,
    git_console_scroll: ScrollHandle,
    last_ai_log_version: (u64, u64),
    ai_log_scroll: ScrollHandle,
    ai_log_search: String,
    /// The parts of the log that are not in their usual state, open or closed.
    ai_log_toggled: HashSet<(u64, ai_log::Part)>,
    terminals: Vec<terminal::PtyTerminal>,
    active_terminal: usize,
    commit_options_open: bool,
    stash_tab_active: bool,
    stash_message: String,
    stash_include_untracked: bool,
    commit_no_verify: bool,
    commit_signoff: bool,
    commit_no_gpg_sign: bool,
    hooks_warning_dismissed: std::collections::HashSet<String>,
    push_after_commit: bool,
    /// A repository and branch to push when the running fetch is over.
    push_after_fetch: Option<(String, String)>,
    fetch: Option<app::network::Fetch>,
    auto_fetch: app::auto_fetch::AutoFetch,
    branch_cleanup: Option<app::branch_cleanup::BranchCleanup>,
    changes: app::network::Changes,
    quit: app::file_editor::Quit,
    draft: app::drafts::SavedDraft,
    parked: std::collections::HashMap<String, app::drafts::ParkedRepo>,
    commit_failure_output: String,
    toolbar_prompt: Option<ToolbarPrompt>,
    upstream_branch_input: String,
    pending_intent_after_add_remote: Option<(String, UpstreamPromptIntent)>,
    toasts: Vec<ToastNotification>,
    next_toast_id: u64,
    ssh_keys: Vec<(String, String)>,
    ssh_key_name: String,
    gpg_sign: bool,
    gpg_format: String,
    gpg_signing_key: String,
    activity_log: Vec<ActivityEntry>,
    activity_open: bool,
    shortcuts_open: bool,
    palette_open: bool,
    palette_query: String,
    palette_selected: usize,
    graph_columns_open: bool,
    reflog_entries: Option<Vec<(String, String, String)>>,
    interactive_rebase: Option<InteractiveRebaseState>,
    rebase_list: gpui::ListState,
    solo_branch: Option<(String, HashSet<String>)>,
    pinned_branch: Option<(String, String)>,
    hidden_branches: HashMap<String, HashSet<String>>,
    hide_tags_in_graph: bool,
    hide_stashes_in_graph: bool,
    stats_contributors: Option<Vec<(usize, String)>>,
    gitflow_open: bool,
    gitflow_name: String,
    lfs_open: bool,
    bisect_open: bool,
    git_config_entries: Option<Vec<(String, String)>>,
    config_key_input: String,
    config_val_input: String,
    commit_menu: Option<CommitContextMenu>,
    file_menu: Option<FileContextMenu>,
    ref_menu: Option<RefContextMenu>,
    tab_menu: Option<TabContextMenu>,
    diff_line_menu: Option<DiffLineContextMenu>,
    hovered_tab: Option<(HoveredTab, f32)>,
    hovered_commit: Option<(usize, f32, f32)>,
    hovered_ref_commit: Option<(usize, f32, f32)>,
    hovered_ref_popover: bool,
    #[allow(dead_code)]
    hovered_wip_file: Option<(bool, String)>,
    hovered_diff_line: Option<(usize, bool)>,
    hovered_diff_line_btn: Option<(usize, bool)>,
    diff_line_selection: Option<(usize, usize, bool)>,
    dragging_diff_selection: bool,
    closed_tabs: Vec<String>,
    tab_order: Vec<WorkspaceTab>,
    tab_midpoints: Rc<RefCell<Vec<(WorkspaceTab, gpui::Pixels)>>>,
    tab_scroll: gpui::ScrollHandle,
    /// The tab that was last scrolled into view.
    revealed_tab: RefCell<Option<WorkspaceTab>>,
    detached_window: bool,
    grep_open: bool,
    grep_query: String,
    grep_results: GrepResults,
    /// The text of the last search in the repository's files.
    grep_searched: Option<String>,
    /// The repository the results are from.
    grep_root: String,
    /// A search that is still running.
    grep_rx: Option<GrepSearch>,
    file_filter: String,
    resizing: Option<(ResizeTarget, f32, f32)>,
    staging_resize_next_initial: Option<f32>,
    working_files_height: std::rc::Rc<std::cell::Cell<f32>>,
    commit_resize_wf_initial: f32,
    dragging_text: Option<(Field, workspace::code_text::FieldLayout, bool)>,
    active_text_layout: std::rc::Rc<std::cell::RefCell<Option<(Field, workspace::code_text::FieldLayout)>>>,
    input_spot: std::rc::Rc<std::cell::RefCell<Option<workspace::text_input::InputSpot>>>,
    composition: Option<workspace::text_input::Composition>,
    /// Undo for the fields without their own. Only the field typed in last keeps its steps.
    text_history: Option<(Field, text_history::TextHistory)>,
    summary_scroll: ScrollHandle,
    description_scroll: ScrollHandle,
    reveal_cursor: std::rc::Rc<std::cell::Cell<bool>>,
    ui_tuner_open: bool,
    available_fonts: Vec<String>,
    font_picker_open: Option<UiFontRole>,
    font_search: String,
    font_list_scroll: ScrollHandle,
    ui_tuner_pos: (f32, f32),
    ui_tuner_size: (f32, f32),
    dragging_tuner_move: Option<(f32, f32, f32, f32)>,
    dragging_tuner_resize: Option<(f32, f32, f32, f32)>,
    ai_result_tab: Option<ai_answers::AiAnswer>,
    /// The kept answers, while their list is shown in the AI tab.
    ai_past_answers: Option<Vec<ai_answers::AiAnswer>>,
    ai_result_scroll: ScrollHandle,
    /// The box for a question about the repository.
    ai_ask_open: bool,
    ai_question: String,
    ai_follow_up: String,
    /// The line to show when a file opens in a view with wrapped lines, counted from 0.
    open_at_line: std::cell::Cell<Option<usize>>,
    sample_mr_pending: bool,
    dragging_slider: Option<(UiMetricKey, f32, f32)>,
    dragging_graph_col: Option<GraphColumn>,
    hover_graph_col: Option<GraphColumn>,
    /// Top and bottom of the ruler, the grab offset, and where on the ruler the drag began.
    dragging_diff_ruler: Option<(f32, f32, f32, f32)>,
    diff_ruler_bounds: std::rc::Rc<std::cell::Cell<(f32, f32)>>,
    /// The lines of each row in a wrapped diff, as last drawn.
    diff_wrapped_rows: std::rc::Rc<std::cell::RefCell<Option<workspace::WrappedRows>>>,
    diff_hscroll: f32,
    /// The most the diff can scroll sideways, as last drawn.
    diff_hscroll_max: std::cell::Cell<f32>,
    /// Where the drag began, the scroll position then, the most it can scroll, and how far the thumb can move.
    dragging_diff_hscroll: Option<(f32, f32, f32, f32)>,
    diff_scroll_axis: Option<(bool, std::time::Instant)>,
    pending_diff_scroll: Option<gpui::ListOffset>,
    ai_busy: bool,
    /// Stops the running AI request. Resolving a merge has its own.
    ai_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ai_title: String,
    ai_suggestion: Option<AiSuggestion>,
    ai_generation_toast: Option<u64>,
    ai_show_key: bool,
    ai_fetching_models: bool,
    ai_fetched_models: Vec<String>,
    /// The list was asked for again while an older request was running.
    ai_refetch_models: bool,
    ai_models_scroll: ScrollHandle,
    ai_model_filter: String,
    gitlab_account: HostAccount,
    github_account: HostAccount,
    /// The service shown in Preferences → Integrations.
    integration_host: GitHost,
    // The `gitlab_` fields below hold the open repository's project, on whichever service it is.
    gitlab_repo_state: gitlab::GitLabRepoState,
    gitlab_repo_checked_root: String,
    gitlab_refresh_progress: Option<GitLabRefreshProgress>,
    gitlab_cache: gitlab::GitLabProjectCache,
    gitlab_bg_rx: Option<GitLabDetectRx>,
    gitlab_mrs: Listing<gitlab::GitLabMergeRequest>,
    gitlab_mrs_loading: bool,
    gitlab_mrs_error: Option<String>,
    gitlab_mrs_open: bool,
    gitlab_mrs_filter: &'static str,
    gitlab_mrs_bg_rx: Option<GitLabMrListRx>,
    gitlab_mr_viewer: Option<GitLabMrViewerState>,
    gitlab_mr_detail_rx: Option<GitLabMrDetailRx>,
    gitlab_pipelines_by_sha: HashMap<String, Vec<gitlab::GitLabPipeline>>,
    gitlab_pipelines_bg_rx: Option<GitLabPipelinesRx>,
    gitlab_pipeline_viewer: Option<GitLabPipelineViewerState>,
    gitlab_pipeline_jobs_rx: Option<GitLabPipelineJobsRx>,
    gitlab_job_log_rx: Option<GitLabJobLogRx>,
    gitlab_issues: Listing<gitlab::GitLabIssue>,
    gitlab_issues_loading: bool,
    gitlab_issues_error: Option<String>,
    gitlab_issues_open: bool,
    gitlab_issues_filter: &'static str,
    gitlab_issues_bg_rx: Option<GitLabIssuesRx>,
    gitlab_issue_viewer: Option<GitLabIssueViewerState>,
    gitlab_issue_detail_rx: Option<GitLabIssueDetailRx>,
    repo_mgmt_tab: &'static str,
    launchpad_section: &'static str,
    launchpad_involvement: &'static str,
    launchpad_search: String,
    launchpad_data: Option<gitlab::GitLabLaunchpadData>,
    launchpad_loading: bool,
    launchpad_error: Option<String>,
    launchpad_last_updated: Option<String>,
    launchpad_rx: Option<LaunchpadDataRx>,
    launchpad_selected_mr: Option<gitlab::GitLabMergeRequest>,
    launchpad_mr_discussions: HashMap<String, Vec<gitlab::GitLabDiscussion>>,
    launchpad_mr_discussions_loading: Option<String>,
    launchpad_mr_discussions_error: Option<(String, String)>,
    launchpad_mr_discussions_rx: Option<LaunchpadDiscussionsRx>,
    launchpad_clone_url_rx: Option<LaunchpadCloneUrlRx>,
    gitlab_last_pipeline_poll: std::time::Instant,
    gitlab_last_jobs_poll: std::time::Instant,
    gitlab_push_pipeline_checks: Vec<std::time::Instant>,
    gitlab_last_mr_poll: std::time::Instant,
    gitlab_last_issue_poll: std::time::Instant,
    last_repo_fingerprint: Option<(String, String)>,
    /// Open file and its stamp when the repository was last loaded.
    loaded_file_stamp: Option<(String, String)>,
    /// Signature of the last selected commit, verified in the background.
    commit_signature: Option<CommitSignature>,
    commit_signature_rx: Option<mpsc::Receiver<CommitSignature>>,
    /// Full ref names behind soloed, hidden, and pinned branches.
    branch_filter_refs: HashMap<String, String>,
    branch_filter_rx: Option<mpsc::Receiver<BranchFilterUpdate>>,
    last_sync_check: std::time::Instant,
    bg_sync_rx: Option<BgSyncRx>,
    /// File-event watcher for the open repository; Git runs only after events.
    repo_watcher: Option<watch::RepoWatcher>,
    /// Root whose watcher could not start, so the app falls back to timed checks.
    repo_watch_failed: Option<String>,
    sync_retry_at: Option<std::time::Instant>,
    sync_retry_delay: Duration,
    /// True only when the user explicitly invoked Refresh Repository (not internal refreshes).
    manual_refresh_toast: bool,
    settings_problem: RefCell<app::drafts::SaveProblem>,
}
/// Each test gets its own settings file, so tests never read or change the real one.
#[cfg(test)]
fn session_file_path() -> std::path::PathBuf {
    thread_local! {
        static DIR: tempfile::TempDir = tempfile::tempdir().unwrap();
    }
    DIR.with(|dir| dir.path().join("session.json"))
}

/// The source folder of a program that is still in its build folder. This is found while running,
/// because a path that is compiled in would name the person who built the app.
fn source_dir_of(program: &std::path::Path) -> Option<std::path::PathBuf> {
    let program = program.canonicalize().ok()?;
    let target = program.ancestors().find(|dir| dir.file_name().is_some_and(|name| name == "target"))?;
    let source = target.parent()?;
    let is_ours = std::fs::read_to_string(source.join("Cargo.toml")).is_ok_and(|text| text.contains("name = \"GitScylla\""));
    is_ours.then(|| source.to_path_buf())
}

#[cfg(not(test))]
fn session_file_path() -> std::path::PathBuf {
    if let Some(dir) = std::env::current_exe().ok().and_then(|exe| source_dir_of(&exe)) {
        return dir.join("session.json");
    }
    if let Some(dir) = platform::app_data_dir() {
        let _ = std::fs::create_dir_all(&dir);
        return dir.join("session.json");
    }
    std::path::PathBuf::from("session.json")
}

fn ensure_macos_gui_path() {
    platform::ensure_gui_path();
}

impl App {
    fn from_session(
        cx: &mut Context<Self>,
        session: Session,
        shot: Option<String>,
        shot_diff: Option<(String, String)>,
        detached_window: bool,
    ) -> Self {
        let mut session = session;
        let mut settings_problem = app::drafts::SaveProblem::default();
        if !detached_window {
            git::set_selected_ssh_key(&session.preferences.ssh_key_path);
            if shot.is_none() && session.preferences.give_tokens_own_entries() {
                settings_problem.update(session.write());
            }
        }
        let mut app = Self {
            repo: git::Repo::default(),
            session,
            selected: None,
            compare_commit: None,
            selected_stash: None,
            file: String::new(),
            diff: String::new(),
            ref_filter: String::new(),
            draft_before_amend: None,
            committing: None,
            summary: String::new(),
            description: String::new(),
            notice: "Ready · Your work stays yours".into(),
            error: false,
            task: None,
            external_diffs: Vec::new(),
            pending_auth_retry: None,
            dialog: None,
            pending_worktree: None,
            removing_worktree: None,
            pending_pick: None,
            picker_active: false,
            settings: false,
            identity_name: String::new(),
            identity_email: String::new(),
            shot,
            shot_diff,
            tab: if detached_window { "Graph" } else { "Repository Management" }.into(),
            commit_files: vec![],
            commit_file_statuses: HashMap::new(),
            commit_file_stats: HashMap::new(),
            stats_rx: None,
            all_commit_files: None,
            show_all_commit_files: false,
            reverse_file_order: false,
            unstaged_open: true,
            staged_open: true,
            ignored_open: true,
            staged_diff: false,
            tree_view: false,
            collapsed_tree_folders: HashSet::new(),
            file_view: false,
            file_contents: None,
            binary_file: None,
            file_inspection: None,
            file_history_state: None,
            blame_lines: None,
            blame_rx: None,
            history_rx: None,
            comparison_hunk: None,
            comparison_data: None,
            graph_cache: None,
            launchpad_list: Default::default(),
            launchpad_request_list: Default::default(),
            browse_list: Default::default(),
            clone_list: Default::default(),
            comparison_list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(100.)),
            wrapped_list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(100.)),
            shown_text: Default::default(),
            history_scroll: gpui::UniformListScrollHandle::new(),
            file_view_scroll: gpui::UniformListScrollHandle::new(),
            blame_scroll: gpui::UniformListScrollHandle::new(),
            file_minimap_bounds: std::rc::Rc::new(std::cell::Cell::new((0.0, 1.0))),
            ai_compose: None,
            ai_merge: Default::default(),
            diff_scroll: ScrollHandle::new(),
            editor_vscroll: ScrollHandle::new(),
            editor_hscroll: ScrollHandle::new(),
            editor_reveal_cursor: std::rc::Rc::new(std::cell::Cell::new(false)),
            whitespace_diff: None,
            merge: None,
            merge_output_scroll: ScrollHandle::new(),
            merge_list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(200.)),
            merge_rows: std::cell::RefCell::new(None),
            merge_expand_context: false,
            merge_wrap_lines: false,
            merge_show_base: true,
            file_editor: None,
            focus: cx.focus_handle(),
            modal_focus: cx.focus_handle(),
            editing: None,
            cursor: 0,
            selection_anchor: 0,
            actions_open: false,
            branch_menu_open: false,
            repo_menu_open: false,
            branch_search: String::new(),
            pull_menu_open: false,
            pull_btn_bounds: std::rc::Rc::new(std::cell::Cell::new((460.0, 92.0))),
            commit_search_open: false,
            commit_search: String::new(),
            diff_search_open: false,
            diff_search: String::new(),
            diff_search_match: None,
            repo_search: String::new(),
            console_search: String::new(),
            console_errors_only: false,
            repo_summaries: HashMap::new(),
            summary_checks: Default::default(),
            sidebar_collapsed: false,
            inspector_collapsed: false,
            sidebar_sections: HashSet::from(["LOCAL", "REMOTE"]),
            sidebar_section_heights: HashMap::new(),
            sidebar_lists: Default::default(),
            sidebar_resize_next_initial: 162.0,
            repo_mgmt_sections: HashSet::from([
                "Open repositories",
                "Favorites",
                "Recent repositories",
                "All repositories",
            ]),
            prefs_section: "General",
            prefs_initial_commits_text: "2000".into(),
            prefs_ai_timeout_text: ai::DEFAULT_TIMEOUT_SECS.to_string(),
            prefs_ai_max_tokens_text: ai::DEFAULT_MAX_TOKENS.to_string(),
            prefs_ai_max_prompt_text: String::new(),
            git_version: git::git_version(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            terminal_open: false,
            bottom_tab: BottomTab::Terminal,
            last_console_version: 0,
            git_console_scroll: ScrollHandle::new(),
            last_ai_log_version: (0, 0),
            ai_log_scroll: ScrollHandle::new(),
            ai_log_search: String::new(),
            ai_log_toggled: HashSet::new(),
            terminals: Vec::new(),
            active_terminal: 0,
            commit_options_open: false,
            stash_tab_active: false,
            stash_message: String::new(),
            stash_include_untracked: true,
            commit_no_verify: false,
            commit_signoff: false,
            commit_no_gpg_sign: false,
            hooks_warning_dismissed: std::collections::HashSet::new(),
            push_after_commit: false,
            push_after_fetch: None,
            fetch: None,
            auto_fetch: Default::default(),
            branch_cleanup: None,
            changes: Default::default(),
            quit: Default::default(),
            draft: Default::default(),
            parked: Default::default(),
            commit_failure_output: String::new(),
            toolbar_prompt: None,
            upstream_branch_input: String::new(),
            pending_intent_after_add_remote: None,
            toasts: Vec::new(),
            next_toast_id: 1,
            ssh_keys: Vec::new(),
            ssh_key_name: "id_ed25519_gitscylla".into(),
            gpg_sign: false,
            gpg_format: "openpgp".into(),
            gpg_signing_key: String::new(),
            activity_log: Vec::new(),
            activity_open: false,
            shortcuts_open: false,
            palette_open: false,
            palette_query: String::new(),
            palette_selected: 0,
            graph_columns_open: false,
            reflog_entries: None,
            interactive_rebase: None,
            rebase_list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(100.)),
            solo_branch: None,
            pinned_branch: None,
            hidden_branches: HashMap::new(),
            hide_tags_in_graph: false,
            hide_stashes_in_graph: false,
            stats_contributors: None,
            gitflow_open: false,
            gitflow_name: String::new(),
            lfs_open: false,
            bisect_open: false,
            git_config_entries: None,
            config_key_input: String::new(),
            config_val_input: String::new(),
            commit_menu: None,
            file_menu: None,
            ref_menu: None,
            tab_menu: None,
            diff_line_menu: None,
            hovered_tab: None,
            hovered_commit: None,
            hovered_ref_commit: None,
            hovered_ref_popover: false,
            hovered_wip_file: None,
            hovered_diff_line: None,
            hovered_diff_line_btn: None,
            diff_line_selection: None,
            dragging_diff_selection: false,
            closed_tabs: Vec::new(),
            tab_order: Vec::new(),
            tab_midpoints: Default::default(),
            tab_scroll: Default::default(),
            revealed_tab: Default::default(),
            detached_window,
            grep_open: false,
            grep_query: String::new(),
            grep_results: Vec::new(),
            grep_searched: None,
            grep_root: String::new(),
            grep_rx: None,
            file_filter: String::new(),
            resizing: None,
            staging_resize_next_initial: None,
            working_files_height: std::rc::Rc::new(std::cell::Cell::new(0.0)),
            commit_resize_wf_initial: 0.0,
            dragging_text: None,
            active_text_layout: std::rc::Rc::new(std::cell::RefCell::new(None)),
            input_spot: Default::default(),
            composition: None,
            text_history: None,
            summary_scroll: ScrollHandle::new(),
            description_scroll: ScrollHandle::new(),
            reveal_cursor: std::rc::Rc::new(std::cell::Cell::new(false)),
            ui_tuner_open: false,
            available_fonts: Vec::new(),
            font_picker_open: None,
            font_search: String::new(),
            font_list_scroll: ScrollHandle::new(),
            ui_tuner_pos: (460.0, 96.0),
            ui_tuner_size: (360.0, 480.0),
            dragging_tuner_move: None,
            dragging_tuner_resize: None,
            ai_result_tab: None,
            ai_past_answers: None,
            ai_result_scroll: ScrollHandle::new(),
            ai_ask_open: false,
            ai_question: String::new(),
            ai_follow_up: String::new(),
            open_at_line: Default::default(),
            sample_mr_pending: false,
            dragging_slider: None,
            dragging_graph_col: None,
            hover_graph_col: None,
            dragging_diff_ruler: None,
            diff_ruler_bounds: std::rc::Rc::new(std::cell::Cell::new((172.0, 720.0))),
            diff_wrapped_rows: Default::default(),
            diff_hscroll: 0.0,
            diff_hscroll_max: std::cell::Cell::new(0.0),
            dragging_diff_hscroll: None,
            diff_scroll_axis: None,
            pending_diff_scroll: None,
            ai_busy: false,
            ai_cancel: None,
            ai_title: String::new(),
            ai_suggestion: None,
            ai_generation_toast: None,
            ai_show_key: false,
            ai_fetching_models: false,
            ai_fetched_models: Vec::new(),
            ai_refetch_models: false,
            ai_models_scroll: ScrollHandle::new(),
            ai_model_filter: String::new(),
            gitlab_account: HostAccount::default(),
            github_account: HostAccount::default(),
            integration_host: GitHost::GitLab,
            gitlab_repo_state: gitlab::GitLabRepoState::NotConfigured,
            gitlab_repo_checked_root: String::new(),
            gitlab_refresh_progress: None,
            gitlab_cache: gitlab::GitLabProjectCache::default(),
            gitlab_bg_rx: None,
            gitlab_mrs: Listing::default(),
            gitlab_mrs_loading: false,
            gitlab_mrs_error: None,
            gitlab_mrs_open: true,
            gitlab_mrs_filter: "All",
            gitlab_mrs_bg_rx: None,
            gitlab_mr_viewer: None,
            gitlab_mr_detail_rx: None,
            gitlab_pipelines_by_sha: HashMap::new(),
            gitlab_pipelines_bg_rx: None,
            gitlab_pipeline_viewer: None,
            gitlab_pipeline_jobs_rx: None,
            gitlab_job_log_rx: None,
            gitlab_issues: Listing::default(),
            gitlab_issues_loading: false,
            gitlab_issues_error: None,
            gitlab_issues_open: true,
            gitlab_issues_filter: "Open",
            gitlab_issues_bg_rx: None,
            gitlab_issue_viewer: None,
            gitlab_issue_detail_rx: None,
            repo_mgmt_tab: "Local",
            launchpad_section: "Merge Requests",
            launchpad_involvement: "Mine",
            launchpad_search: String::new(),
            launchpad_data: None,
            launchpad_loading: false,
            launchpad_error: None,
            launchpad_last_updated: None,
            launchpad_rx: None,
            launchpad_selected_mr: None,
            launchpad_mr_discussions: HashMap::new(),
            launchpad_mr_discussions_loading: None,
            launchpad_mr_discussions_error: None,
            launchpad_mr_discussions_rx: None,
            launchpad_clone_url_rx: None,
            gitlab_last_pipeline_poll: std::time::Instant::now(),
            gitlab_last_jobs_poll: std::time::Instant::now(),
            gitlab_push_pipeline_checks: Vec::new(),
            gitlab_last_mr_poll: std::time::Instant::now(),
            gitlab_last_issue_poll: std::time::Instant::now(),
            last_repo_fingerprint: None,
            loaded_file_stamp: None,
            commit_signature: None,
            commit_signature_rx: None,
            branch_filter_refs: HashMap::new(),
            branch_filter_rx: None,
            last_sync_check: std::time::Instant::now(),
            bg_sync_rx: None,
            repo_watcher: None,
            repo_watch_failed: None,
            sync_retry_at: None,
            sync_retry_delay: SYNC_RETRY_MIN,
            manual_refresh_toast: false,
            settings_problem: settings_problem.into(),
        };
        if let Some(problem) = app.session.load_problem.take().filter(|_| !detached_window) {
            app.push_toast(ToastVariant::Error, "Some settings were reset", problem, 120_000);
        }
        app.prefs_initial_commits_text = app.session.preferences.initial_commits.to_string();
        app.prefs_ai_timeout_text = app
            .session
            .preferences
            .ai
            .effective_timeout_secs()
            .to_string();
        app.prefs_ai_max_tokens_text = app
            .session
            .preferences
            .ai
            .effective_max_tokens()
            .to_string();
        app.prefs_ai_max_prompt_text = app
            .session
            .preferences
            .ai
            .max_diff_size
            .map(|size| size.to_string())
            .unwrap_or_default();
        let is_git_dir = |p: &str| {
            !p.is_empty()
                && git::is_own_git_repo_root(p)
        };
        let mut lost: Vec<String> = Vec::new();
        app.session.open_tabs.retain(|p| {
            let keep = is_git_dir(p);
            if !keep && !p.is_empty() {
                lost.push(p.clone());
            }
            keep
        });
        if app.session.preferences.remember_tabs && !lost.is_empty() {
            let reasons: Vec<_> = lost
                .iter()
                .map(|path| format!("{path}: {}", git::open_problem(path).lines().next().unwrap_or_default()))
                .collect();
            let title = if lost.len() == 1 { "Could not reopen a repository" } else { "Could not reopen some repositories" };
            app.push_toast(ToastVariant::Error, title, reasons.join("\n"), 15000);
        }
        if let Some(id) = app.session.ai_answer.filter(|_| app.session.preferences.remember_tabs) {
            if let Ok(answers) = ai_answers::load() {
                app.ai_result_tab = answers.into_iter().find(|answer| answer.id == id);
                app.session.ai_answer = app.ai_result_tab.as_ref().map(|answer| answer.id);
            }
        }
        if !detached_window && !app.session.preferences.remember_tabs {
            app.session.open_tabs.clear();
            app.session.active.clear();
            app.session.ai_answer = None;
            app.show_repository_management();
        } else {
            if !app.session.active.is_empty() && !is_git_dir(&app.session.active) {
                app.session.active.clear();
            }
            if app.session.open_tabs.is_empty() && !app.session.active.is_empty() {
                app.session.open_tabs.push(app.session.active.clone());
            }
            if app.session.active.is_empty() {
                if let Some(first) = app.session.open_tabs.first().cloned() {
                    app.session.active = first;
                }
            }
            if !app.session.active.is_empty() {
                let path = app.session.active.clone();
                app.open(path);
            } else {
                app.show_repository_management();
            }
        }
        app
    }
    fn real(&self) -> bool {
        !self.repo.root.is_empty()
    }
    fn capture_window_bounds(&mut self, window: &gpui::Window) {
        if self.shot.is_some() {
            return;
        }
        if let Some(saved) = SavedWindowBounds::from_window_bounds(window.window_bounds()) {
            self.session.window_bounds = Some(saved);
        }
    }

    fn save(&self) {
        if !self.detached_window && self.shot.is_none() {
            self.settings_problem.borrow_mut().update(self.session.write());
        }
    }
    fn open(&mut self, path: String) {
        if path.is_empty() {
            return;
        }
        self.start("Opening repository", path, vec![], true);
    }
    fn start(&mut self, label: &str, path: String, args: Vec<String>, reload: bool) {
        self.start_git_task(label, path, args, reload, 0, None, None);
    }

    /// How many commits to load. `keep_loaded` includes the older ones already on screen.
    fn history_limit(&self, keep_loaded: bool) -> usize {
        let preferences = &self.session.preferences;
        let limit = if preferences.show_all_commits || !preferences.lazy_load_commits {
            100_000
        } else {
            preferences.initial_commits.max(500)
        };
        if keep_loaded { limit.max(self.repo.commits.len()) } else { limit }
    }

    #[allow(clippy::too_many_arguments)]
    fn start_git_task(
        &mut self,
        label: &str,
        path: String,
        args: Vec<String>,
        reload: bool,
        undo_direction: i8,
        pull_upstream: Option<git::PullUpstream>,
        interactive_rebase: Option<InteractiveRebaseState>,
    ) {
        let changes = std::mem::take(&mut self.changes);
        if undo_direction == 0 && args.first().is_some_and(|arg| arg == "fetch") {
            return self.start_fetch(label, path, args);
        }
        if self.busy() || self.blocked_by_fetch(&args) {
            return;
        }
        if path != self.repo.root && self.guard_draft() { return; }
        if app::network::uses_remotes(&args) {
            self.stop_auto_fetch();
        }
        let is_operation_recovery = self.repo.pending_operation.is_some()
            || matches!(
                label,
                "Abort operation" | "Skip commit"
            )
            || label.starts_with("Continue ");
        let undo_before = if !self.real() || self.repo.root != path {
            None
        } else if label == "Skip commit" || label.starts_with("Continue ") {
            // Finishing an operation is undone back to where it started.
            self.repo.pending_operation.and_then(|operation| git::operation_start(&path, operation))
        } else if !is_operation_recovery
            && (!args.is_empty() || interactive_rebase.is_some())
        {
            undo_point(&path)
        } else {
            None
        };
        let (tx, rx) = mpsc::channel();
        self.notice = label.into();
        self.error = false;
        let next_toast = self.next_toast_id;
        match label {
            "Push" | "Force push (with lease)" | "Set upstream & push" => {
                let remote = self.primary_remote();
                let branch = self.repo.branch.trim();
                self.show_toast(
                    ToastVariant::Loading,
                    "Pushing…",
                    format!("{branch} to {remote}"),
                    30_000,
                );
            }
            "Push tag" | "Push all tags" => {
                let remote = self.primary_remote();
                self.show_toast(
                    ToastVariant::Loading,
                    "Pushing Tags…",
                    format!("Pushing tags to {remote}"),
                    30_000,
                );
            }
            "Pull" | "Pull (ff-only)" | "Pull (rebase)" => {
                let remote = self.primary_remote();
                let branch = self.repo.branch.trim();
                self.show_toast(
                    ToastVariant::Loading,
                    "Pulling…",
                    format!("{branch} from {remote}"),
                    30_000,
                );
            }
            _ => {}
        }
        let limit = self.history_limit(self.repo.root == path && label != "Reload graph");
        let discard_all = label == "Discard all changes";
        let reset = matches!(label, "Reset Soft" | "Reset Mixed" | "Reset Hard");
        let hard_reset = label == "Reset Hard";
        let abort_conflicts = label == "Abort conflicted changes";
        let drop_commit = label == "Drop commit";
        let existing_repo = self.real() && self.repo.root == path && label != "Initialize repository";
        let history_action = matches!(args.first().map(String::as_str), Some("merge" | "rebase" | "cherry-pick" | "revert"));
        let operation_control = matches!(label, "Abort operation" | "Skip commit") || label.starts_with("Continue ");
        let expected_operation = self.repo.pending_operation;
        let history_target = (reset || drop_commit || discard_all || abort_conflicts || history_action || operation_control)
            .then(|| (git::current_branch(&path), git::head_sha(&path)));
        let amend_target = if label == "Commit" {
            self.draft_before_amend.as_ref().map(|draft| draft.target.clone())
        } else {
            None
        };
        let command_summary = if discard_all {
            "Discard tracked changes and clean untracked files".to_string()
        } else if interactive_rebase.is_some() {
            "git rebase -i".to_string()
        } else if args.is_empty() {
            "git status / log".to_string()
        } else {
            format!("git {}", args.join(" "))
        };
        let pull_target = args.first().is_some_and(|arg| arg == "pull").then(|| {
            let branch = (self.repo.branch != "Detached HEAD").then(|| self.repo.branch.clone());
            (branch, git::head_sha(&path))
        });
        let undo_entry = match undo_direction {
            -1 => self.undo_stack.last(),
            1 => self.redo_stack.last(),
            _ => None,
        }.cloned();
        let command_summary = match undo_entry.as_ref().and_then(|entry| entry.saved.as_ref()) {
            Some((git::Saved::File { path, .. }, _)) => format!("Put back {path}"),
            Some(_) => "git reset --soft and restore the staged files".into(),
            None => command_summary,
        };
        let (saved_tx, saved_rx) = mpsc::channel();
        let stash_snapshot = match args.as_slice() {
            [tool, operation, ..] if tool == "stash"
                && matches!(operation.as_str(), "apply" | "pop" | "drop" | "clear" | "branch") =>
            {
                Some(self.repo.stash_ids.clone())
            }
            _ => None,
        };
        let is_network_action = matches!(args.first().map(String::as_str), Some("fetch" | "pull" | "push" | "submodule"))
            || matches!(
                (args.first().map(String::as_str), args.get(1).map(String::as_str)),
                (Some("remote"), Some("prune")) | (Some("lfs"), Some("fetch" | "pull" | "push"))
            );
        let retry_ctx = is_network_action.then(|| RetryContext {
            label: label.into(),
            path: path.clone(),
            args: args.clone(),
            reload,
            load_path: path.clone(),
            url_hint: String::new(),
            pull_target: pull_target.clone(),
            pull_upstream: pull_upstream.clone(),
        });
        let toast = is_network_action.then(|| {
            if self.next_toast_id > next_toast {
                next_toast
            } else {
                self.push_toast(ToastVariant::Loading, format!("{label}…"), "", 0)
            }
        });
        let cancel = is_network_action.then(git::Cancel::default);
        let watched = cancel.clone();
        let request = (undo_direction == 0 && matches!(changes, app::network::Changes::Leave))
            .then(|| app::network::Request::new(label, &path, &args, pull_upstream.as_ref(), interactive_rebase.as_ref()))
            .flatten();
        let (aside_tx, aside_rx) = mpsc::channel();
        let name = label.to_owned();
        let restore_file = label == "Restore file";
        let protect_staging = label.starts_with("Stage ")
            || label.starts_with("Unstage ")
            || matches!(label, "Restore file" | "Commit");
        std::thread::spawn(move || {
            if let Some(cancel) = watched {
                cancel.watch_this_thread();
            }
            let result = (|| {
                if existing_repo && !git::is_own_git_repo_root(&path) {
                    return Err("The repository moved or is unavailable. Reopen it before continuing.".into());
                }
                let mut put_back = None;
                if let Some(entry) = &undo_entry {
                    let (head, branch, target_head, target_branch) = if undo_direction < 0 {
                        (&entry.after_head, &entry.after_branch, &entry.prev_head, &entry.prev_branch)
                    } else {
                        (&entry.prev_head, &entry.prev_branch, &entry.after_head, &entry.after_branch)
                    };
                    if let Some((before, after)) = &entry.saved {
                        let (now, target) = if undo_direction < 0 { (after, before) } else { (before, after) };
                        git::guard_undo_position(&path, head, branch)?;
                        git::guard_saved(&path, now)?;
                        put_back = Some((target, target_head));
                    } else {
                        git::guard_undo_redo(&path, head, branch)?;
                    }
                    if args.iter().any(|arg| arg == "--keep") {
                        // Git's --keep protects untracked files but replaces ignored ones.
                        git::guard_reset_obstructions(&path, target_head, true)?;
                    }
                    if target_branch != branch && target_branch != "Detached HEAD" {
                        let target_ref = format!("refs/heads/{target_branch}");
                        if git::head_of_ref(&path, &target_ref).as_ref() != Some(target_head) {
                            return Err(format!("Branch {target_branch} moved or was deleted."));
                        }
                    }
                }
                if let Some(expected) = stash_snapshot {
                    git::guard_stash_snapshot(&path, &expected)?;
                }
                if let Some(expected) = &history_target {
                    git::guard_history_target(&path, expected)?;
                    if !operation_control {
                        git::guard_history_operation(&path)?;
                    }
                }
                if let Some(expected) = &amend_target {
                    git::guard_history_target(&path, expected)?;
                    git::guard_history_operation(&path)?;
                }
                if drop_commit {
                    git::guard_drop_commit(&path, args.last().ok_or("Missing commit to drop")?)?;
                }
                let mut args = args;
                if reset {
                    let target = args.last_mut().ok_or("Missing reset target")?;
                    let revision = format!("{target}^{{commit}}");
                    *target = git::run(&path, &["rev-parse", "--verify", "--end-of-options", &revision])?
                        .trim_end().to_string();
                    if hard_reset {
                        git::guard_reset_obstructions(&path, target, false)?;
                    }
                }
                if let Some(expected) = &pull_target {
                    git::guard_history_target(&path, expected)?;
                }
                if let Some(upstream) = pull_upstream {
                    upstream.prepare_pull(&path, &args, |args| git::run_network_action(&path, args))?;
                }
                if let Some(expected) = &pull_target {
                    git::guard_history_target(&path, expected)?;
                }
                let set_aside = matches!(changes, app::network::Changes::SetAside);
                // These two are meant to replace the file.
                let replaces_file = restore_file || put_back.is_some();
                let act = || Ok(if let Some((target, head)) = put_back {
                    git::put_back(&path, target, head)?;
                    String::new()
                } else if discard_all {
                    git::discard_all_changes(&path)?
                } else if abort_conflicts {
                    git::abort_conflicts(&path)?
                } else if let Some(state) = interactive_rebase {
                    git::guard_history_target(&path, &state.target)?;
                    let todo: Vec<_> = state.steps.iter().map(|step| format!("{} {}", step.action, step.sha)).collect();
                    let rewords: Vec<_> = state
                        .steps
                        .iter()
                        .filter(|step| step.action == "reword")
                        .map(|step| {
                            let body = git::commit_body(&path, &step.sha)?;
                            Ok(format!("{}\n\n{body}", step.new_message.trim()))
                        })
                        .collect::<Result<_, String>>()?;
                    git::run_interactive_rebase(&path, &state.base, &todo, &rewords)?
                } else if operation_control {
                    let operation = expected_operation.ok_or("There is no Git operation in progress.")?;
                    let flag = args.last().ok_or("Missing Git recovery action.")?;
                    git::run_operation_control(&path, operation, flag)?
                } else if let app::network::Changes::PutBack(stash) = &changes {
                    git::put_back_changes_set_aside(&path, stash)?;
                    String::new()
                } else if args.is_empty() {
                    String::new()
                } else {
                    let args: Vec<&str> = args.iter().map(String::as_str).collect();
                    if protect_staging {
                        let paths = args.iter().position(|arg| *arg == "--")
                            .map_or(&[][..], |separator| &args[separator + 1..]);
                        git::guard_staging_conflicts(&path, paths)?;
                    }
                    if args.starts_with(&["stash", "push"]) {
                        git::guard_stash(&path, &args)?;
                    } else if let ["switch", .., target] = args[..] {
                        git::guard_switch(&path, target)?;
                    } else if matches!(args[..], ["stash", "apply" | "pop" | "branch", ..]) {
                        git::guard_unstash(&path, &args)?;
                    }
                    let restored = args.last().filter(|_| restore_file);
                    let before = restored.map(|file| git::save_file(&path, file)).transpose()?;
                    let out = if matches!(args.first(), Some(&("fetch" | "pull" | "push" | "submodule")))
                        || matches!(
                            (args.first(), args.get(1)),
                            (Some(&"remote"), Some(&"prune"))
                                | (Some(&"lfs"), Some(&("fetch" | "pull" | "push")))
                        )
                    {
                        git::run_network_action(&path, &args)?
                    } else if history_action {
                        git::run_history_action(&path, &args)?
                    } else if let ["stash", action @ ("apply" | "pop"), "--index", ref stash @ ..] = args[..] {
                        git::unstash_with_index(&path, action, stash.first().unwrap_or(&"stash@{0}"))?
                    } else {
                        git::run(&path, &args)?
                    };
                    if let (Some(file), Some(before)) = (restored, before) {
                        // Taken at once, so that later edits are never mistaken for the restored version.
                        if let Ok(after) = git::save_file(&path, file) {
                            let _ = saved_tx.send((before, after));
                        }
                    }
                    out
                });
                let act = || if replaces_file || !existing_repo {
                    act()
                } else {
                    git::keeping_hidden_edits(&path, act)
                };
                let out = if set_aside {
                    let (out, aside) = git::with_changes_aside(&path, &name, act);
                    if let Some(aside) = aside {
                        let _ = aside_tx.send(aside);
                    }
                    out?
                } else {
                    let out: Result<String, String> = act();
                    out?
                };
                let repo = if reload {
                    git::load_with_fingerprint(&path, limit).map(Some)
                } else {
                    Ok(None)
                };
                Ok((out, repo))
            })();
            let _ = tx.send(result);
        });
        self.task = Some(Task {
            rx,
            label: label.into(),
            command: command_summary,
            history_only: false,
            undo_before,
            undo_direction,
            saved: Some(saved_rx),
            retry_ctx,
            toast,
            cancel,
            request,
            aside: Some(aside_rx),
            split: None,
        });
    }

    fn execute_pull_mode(&mut self) {
        let mode = self.session.pull_mode;
        self.execute_specific_pull_mode(mode);
    }

    pub(crate) fn execute_specific_pull_mode(&mut self, mode: PullMode) {
        if !self.real() {
            return;
        }
        if self.is_detached_head() && mode != PullMode::FetchAll {
            self.notice = "Pull is not available while HEAD is detached; use Fetch All instead".into();
            self.error = true;
            return;
        }
        if self.remote_names().is_empty() {
            let op = if mode == PullMode::FetchAll {
                "fetch"
            } else {
                "pull"
            };
            if mode != PullMode::FetchAll {
                let branch = self.repo.branch.trim().to_string();
                if !branch.is_empty() && branch != "HEAD" {
                    self.pending_intent_after_add_remote =
                        Some((branch, UpstreamPromptIntent::Pull(mode)));
                }
            }
            self.toolbar_prompt = Some(ToolbarPrompt::NoRemote { op });
            return;
        }
        if mode != PullMode::FetchAll {
            let branch = self.repo.branch.trim().to_string();
            if git::branch_upstream(&self.repo.root, &branch).is_none() {
                self.open_set_upstream_prompt(&branch, UpstreamPromptIntent::Pull(mode));
                return;
            }
        }
        if mode == PullMode::PullRebase {
            self.dialog(mode.action_name(), "");
            if self.dialog.as_ref().is_some_and(|dialog| dialog.preview.is_some()) {
                return;
            }
            self.dialog = None;
        }
        let args = mode.args(self.session.preferences.auto_prune);
        self.action(mode.action_name(), &args);
    }

    /// Starts at once unless merge commits would be lost, which needs a review.
    pub(crate) fn confirm_remote_merge(&mut self, branch: &str) {
        let name = git::merge_name(&self.repo.root, &Self::branch_ref(branch, true));
        self.dialog("Merge branch", &name);
    }

    pub(crate) fn rebase_onto(&mut self, reference: &str) {
        self.dialog("Rebase onto branch", reference);
        if self.dialog.as_ref().is_some_and(|dialog| dialog.preview.is_none()) {
            self.dialog = None;
            self.action("Rebase", &["rebase", "--no-update-refs", "--no-autostash", "--", reference]);
        }
    }

    pub(crate) fn is_detached_head(&self) -> bool {
        self.real() && self.repo.branch == "Detached HEAD"
    }

    fn perform_undo(&mut self) {
        self.move_history(false);
    }

    fn perform_redo(&mut self) {
        self.move_history(true);
    }

    fn move_history(&mut self, redo: bool) {
        if !self.real() || self.busy() {
            return;
        }
        let (verb, direction, entry) = if redo {
            ("Redo", 1, self.redo_stack.last())
        } else {
            ("Undo", -1, self.undo_stack.last())
        };
        let Some(entry) = entry else {
            self.notice = format!("Nothing to {}", verb.to_lowercase());
            return;
        };
        let root = self.repo.root.clone();
        let (expected_head, expected_branch, target_head, target_branch) = if redo {
            (&entry.prev_head, &entry.prev_branch, &entry.after_head, &entry.after_branch)
        } else {
            (&entry.after_head, &entry.after_branch, &entry.prev_head, &entry.prev_branch)
        };
        let guard = match &entry.saved {
            Some(_) => git::guard_undo_position(&root, expected_head, expected_branch),
            None => git::guard_undo_redo(&root, expected_head, expected_branch),
        };
        if let Err(error) = guard {
            self.notice = error;
            self.error = true;
            return;
        }
        if let Some((before, after)) = &entry.saved {
            let label = format!("{verb} {}", entry.label);
            if let Err(error) = git::guard_saved(&root, if redo { before } else { after }) {
                self.notice = error;
                self.error = true;
                if matches!(before, git::Saved::File { .. }) {
                    // The newer contents win. Earlier actions can still be undone.
                    self.notice.push_str(&format!(" {label} was skipped to keep the new contents."));
                    if redo { self.redo_stack.pop() } else { self.undo_stack.pop() };
                }
                return;
            }
            self.start_git_task(&label, root, Vec::new(), true, direction, None, None);
            return;
        }
        let args = if target_branch == "Detached HEAD" {
            vec!["switch".into(), "--detach".into(), target_head.clone()]
        } else if target_branch != expected_branch {
            let target_ref = format!("refs/heads/{target_branch}");
            if git::head_of_ref(&root, &target_ref).as_ref() != Some(target_head) {
                self.notice = format!("Branch {target_branch} moved or was deleted.");
                self.error = true;
                return;
            }
            vec!["switch".into(), "--".into(), target_branch.clone()]
        } else {
            let mode = git::undo_reset_mode(&entry.label);
            vec!["reset".into(), mode.into(), "--no-recurse-submodules".into(), target_head.clone()]
        };
        let mut args = args;
        if args[0] == "switch" {
            args.splice(1..1, ["--no-overwrite-ignore".into(), "--no-guess".into(), "--no-recurse-submodules".into()]);
        }
        self.start_git_task(
            &format!("{verb} {}", entry.label), root, args, true, direction, None, None,
        );
    }

    /// How many lines of text fit in the terminal panel.
    fn terminal_rows(&self) -> u16 {
        let height = self.session.preferences.terminal_height.clamp(120., 520.);
        (((height - 46.) / 15.5).floor() as u16).max(4)
    }

    fn spawn_terminal_tab(&mut self) {
        let cwd = if self.real() {
            self.repo.root.clone()
        } else {
            std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| ".".into())
        };
        let shell = self.session.preferences.terminal_shell.clone();
        match terminal::PtyTerminal::spawn(&cwd, &shell, self.terminal_rows(), 110) {
            Ok(pty) => {
                self.terminals.push(pty);
                self.active_terminal = self.terminals.len() - 1;
                self.bottom_tab = BottomTab::Terminal;
                self.terminal_open = true;
                self.editing = Some(Field::Terminal);
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    fn open_or_toggle_terminal(&mut self) {
        if self.terminal_open {
            self.terminal_open = false;
            if self.editing == Some(Field::Terminal) {
                self.editing = None;
            }
        } else {
            if self.terminals.is_empty() {
                self.spawn_terminal_tab();
            } else {
                self.terminal_open = true;
                self.editing = Some(Field::Terminal);
            }
        }
    }

    fn close_terminal_tab(&mut self, idx: usize) {
        if idx < self.terminals.len() {
            self.terminals.remove(idx);
            if self.terminals.is_empty() {
                self.terminal_open = false;
                self.active_terminal = 0;
                if self.editing == Some(Field::Terminal) {
                    self.editing = None;
                }
            } else {
                if idx < self.active_terminal {
                    self.active_terminal -= 1;
                }
                self.active_terminal = self.active_terminal.min(self.terminals.len() - 1);
                if self.bottom_tab == BottomTab::Terminal {
                    self.editing = Some(Field::Terminal);
                }
            }
        }
    }

    fn open_git_console(&mut self) {
        self.terminal_open = true;
        self.bottom_tab = BottomTab::GitConsole;
        // Newest command sits at the bottom, so opening the console starts there.
        self.git_console_scroll.scroll_to_bottom();
        self.last_console_version = git::console_version();
        if self.editing == Some(Field::Terminal) {
            self.editing = None;
        }
    }

    fn open_ai_log(&mut self) {
        self.terminal_open = true;
        self.bottom_tab = BottomTab::AiLog;
        self.ai_log_scroll.scroll_to_bottom();
        self.last_ai_log_version = ai_log::version();
        if self.editing == Some(Field::Terminal) {
            self.editing = None;
        }
    }

    fn ai_log_open(&self) -> bool {
        self.terminal_open && self.bottom_tab == BottomTab::AiLog
    }

    pub(crate) fn poll_bg_sync(&mut self) -> bool {
        if let Some(rx) = &self.bg_sync_rx {
            match rx.try_recv() {
                Ok((root, fp, maybe_repo)) => {
                    self.bg_sync_rx = None;
                    if !self.real() || self.repo.root != root {
                        return false;
                    }
                    if self.task.is_some() {
                        // This result may be out of date. Check again after the task.
                        self.sync_retry_at = Some(std::time::Instant::now());
                        return false;
                    }
                    self.last_repo_fingerprint = Some((root, fp));
                    self.sync_retry_at = None;
                    self.sync_retry_delay = SYNC_RETRY_MIN;
                    if let Some(repo) = maybe_repo {
                        self.replace_repo_preserving_selection(repo);
                        if !self.file.is_empty()
                            && self.selected.is_none()
                            && self.selected_stash.is_none()
                        {
                            self.reload_current_diff();
                        }
                        return true;
                    }
                    return false;
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.bg_sync_rx = None;
                    // The check failed (repository missing or Git error). Retry
                    // with a growing delay instead of spinning.
                    self.sync_retry_at = Some(std::time::Instant::now() + self.sync_retry_delay);
                    self.sync_retry_delay = (self.sync_retry_delay * 2).min(SYNC_RETRY_MAX);
                }
            }
        }
        if !self.real() || self.task.is_some() || self.shot.is_some() {
            return false;
        }
        let root = self.repo.root.clone();
        if !self.sync_check_due(&root) {
            return false;
        }
        self.last_sync_check = std::time::Instant::now();
        self.sync_retry_at = None;
        let prev_fp = self
            .last_repo_fingerprint
            .as_ref()
            .filter(|(r, _)| r == &root)
            .map(|(_, fp)| fp.clone());
        let open_file = (!self.file.is_empty()).then(|| self.file.clone());
        // Without a baseline, compare with the state recorded when loading.
        let prev_fp = prev_fp.or_else(|| {
            let state = self.repo.fingerprint.as_deref()?;
            let stamp = match &self.loaded_file_stamp {
                Some((path, stamp)) if *path == self.file => stamp.clone(),
                _ => git::open_file_stamp(&root, open_file.as_deref()),
            };
            Some(git::join_fingerprint(state, &stamp))
        });
        let limit = self
            .session
            .preferences
            .initial_commits
            .max(self.repo.commits.len())
            .max(500);
        let (tx, rx) = mpsc::channel();
        self.bg_sync_rx = Some(rx);
        std::thread::spawn(move || {
            let Some(fp) = git::repo_fingerprint(&root, open_file.as_deref()) else {
                return;
            };
            let loaded = match prev_fp {
                Some(ref old) if old != &fp => match git::load_with_history(&root, limit) {
                    Ok(repo) => Some(repo),
                    Err(_) => return, // Keep the old fingerprint so the next poll retries.
                },
                _ => None,
            };
            let _ = tx.send((root, fp, loaded));
        });
        false
    }

    /// Call after loading a repository so the next check compares with it.
    pub(crate) fn reset_sync_baseline(&mut self) {
        self.last_repo_fingerprint = None;
        self.bg_sync_rx = None;
        self.last_sync_check = std::time::Instant::now();
        let stamp = git::open_file_stamp(&self.repo.root, Some(&self.file));
        self.loaded_file_stamp = Some((self.file.clone(), stamp));
    }

    /// Verifies the selected commit's signature without blocking the window.
    pub(crate) fn poll_commit_signature(&mut self) -> bool {
        let selected = self
            .selected
            .filter(|_| self.real())
            .and_then(|index| self.repo.commits.get(index))
            .map(|commit| commit.id.clone());
        if let Some(rx) = &self.commit_signature_rx {
            match rx.try_recv() {
                Ok(signature) => {
                    self.commit_signature_rx = None;
                    self.commit_signature = Some(signature);
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => self.commit_signature_rx = None,
            }
        }
        let Some(id) = selected else { return false };
        if self.commit_signature.as_ref().is_some_and(|(known, ..)| *known == id) {
            return false;
        }
        let root = self.repo.root.clone();
        let (tx, rx) = mpsc::channel();
        self.commit_signature_rx = Some(rx);
        std::thread::spawn(move || {
            let (status, signer) = git::commit_signature(&root, &id).unwrap_or_default();
            let _ = tx.send((id, status, signer));
        });
        false
    }

    /// Recomputes soloed, hidden, and pinned branches after a reload.
    pub(crate) fn refresh_branch_filters(&mut self) {
        self.branch_filter_rx = None;
        if !self.real()
            || (self.solo_branch.is_none() && self.pinned_branch.is_none() && self.hidden_branches.is_empty())
        {
            return;
        }
        let root = self.repo.root.clone();
        let limit = self.repo.commits.len().max(2000);
        let refs = self.branch_filter_refs.clone();
        let solo = self.solo_branch.as_ref().map(|(name, _)| name.clone());
        let pinned = self.pinned_branch.as_ref().map(|(name, _)| name.clone());
        let hidden: Vec<String> = self.hidden_branches.keys().cloned().collect();
        let (tx, rx) = mpsc::channel();
        self.branch_filter_rx = Some(rx);
        std::thread::spawn(move || {
            // Keep the old commits when Git fails but the branch still exists.
            let commits = |name: String, load: fn(&str, &str, usize) -> Result<HashSet<String>, String>| {
                let reference = refs.get(&name)?;
                match load(&root, reference, limit) {
                    Ok(ids) => Some((name, Some(ids))),
                    Err(_) if git::head_of_ref(&root, reference).is_none() => Some((name, None)),
                    Err(_) => None,
                }
            };
            let solo = solo.and_then(|name| commits(name, git::branch_commit_ids));
            let hidden = hidden
                .into_iter()
                .filter_map(|name| commits(name, git::branch_exclusive_commit_ids))
                .collect();
            let pinned = pinned.and_then(|name| {
                let head = git::head_of_ref(&root, refs.get(&name)?);
                Some((name, head))
            });
            let _ = tx.send(BranchFilterUpdate { root, solo, pinned, hidden });
        });
    }

    pub(crate) fn poll_branch_filters(&mut self) -> bool {
        let Some(rx) = &self.branch_filter_rx else { return false };
        let update = match rx.try_recv() {
            Ok(update) => update,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.branch_filter_rx = None;
                return false;
            }
        };
        self.branch_filter_rx = None;
        if self.repo.root != update.root {
            return false;
        }
        // Skip filters the user turned off or changed in the meantime.
        if let Some((name, ids)) = update.solo {
            if self.solo_branch.as_ref().is_some_and(|(active, _)| *active == name) {
                self.solo_branch = ids.map(|ids| (name, ids));
            }
        }
        if let Some((name, head)) = update.pinned {
            if self.pinned_branch.as_ref().is_some_and(|(active, _)| *active == name) {
                self.pinned_branch = head.map(|head| (name, head));
                self.graph_cache = None;
            }
        }
        for (name, ids) in update.hidden {
            match ids {
                Some(ids) => {
                    if let Some(hidden) = self.hidden_branches.get_mut(&name) {
                        *hidden = ids;
                    }
                }
                None => {
                    self.hidden_branches.remove(&name);
                }
            }
        }
        true
    }

    /// Starts (or restarts) the file watcher for `root`. Returns false when
    /// file events are unavailable and timed checks must be used instead.
    fn ensure_repo_watcher(&mut self, root: &str) -> bool {
        if self.repo_watcher.as_ref().is_some_and(|w| w.root == root) {
            return true;
        }
        if self.repo_watch_failed.as_deref() == Some(root) {
            return false;
        }
        self.repo_watcher = None;
        match watch::RepoWatcher::start(root) {
            Ok(watcher) => {
                self.repo_watcher = Some(watcher);
                self.repo_watch_failed = None;
                self.sync_retry_at = None;
                self.sync_retry_delay = SYNC_RETRY_MIN;
                true
            }
            Err(err) => {
                self.repo_watch_failed = Some(root.to_string());
                self.notice = format!(
                    "File watching is unavailable ({err}); checking for repository changes every {}s.",
                    FALLBACK_POLL.as_secs()
                );
                false
            }
        }
    }

    /// Git is asked for the repository state only when file events say
    /// something changed, once to set a baseline after opening or after the
    /// app's own operations, on a backed-off retry after a failed check, or
    /// on a slow timer when file events are unavailable.
    fn sync_check_due(&mut self, root: &str) -> bool {
        let watching = self.ensure_repo_watcher(root);
        let mut due = false;
        if let Some(watcher) = self.repo_watcher.as_mut().filter(|w| w.root == root) {
            due |= watcher.take_due();
        }
        let since_last = self.last_sync_check.elapsed();
        if !watching && since_last >= FALLBACK_POLL {
            due = true;
        }
        let has_baseline = self
            .last_repo_fingerprint
            .as_ref()
            .is_some_and(|(r, _)| r == root);
        if !has_baseline && self.sync_retry_at.is_none() && since_last >= BASELINE_DELAY {
            due = true;
        }
        if self
            .sync_retry_at
            .is_some_and(|at| std::time::Instant::now() >= at)
        {
            due = true;
        }
        due
    }

    fn poll_terminal(&mut self) -> bool {
        let pty_dirty = self
            .terminals
            .get(self.active_terminal)
            .is_some_and(terminal::PtyTerminal::take_dirty);
        let ver = git::console_version();
        let console_dirty = self.bottom_tab == BottomTab::GitConsole && ver != self.last_console_version;
        if console_dirty {
            self.last_console_version = ver;
            if self.session.preferences.git_console_autoscroll {
                self.git_console_scroll.scroll_to_bottom();
            }
        }
        let mut log_dirty = false;
        if self.bottom_tab == BottomTab::AiLog {
            let version = ai_log::version();
            log_dirty = version != self.last_ai_log_version;
            if log_dirty {
                self.last_ai_log_version = version;
                // Someone who scrolled up to read is not pulled back down by each new word.
                let below = self.ai_log_scroll.max_offset().height + self.ai_log_scroll.offset().y;
                if self.session.preferences.git_console_autoscroll && below < px(40.) {
                    self.ai_log_scroll.scroll_to_bottom();
                }
            }
        }
        pty_dirty || console_dirty || log_dirty
    }

    fn show_launchpad(&mut self) {
        self.editing = None;
        self.hovered_tab = None;
        self.settings = false;
        self.tab = "Launchpad".into();
        if self.any_host_enabled()
            && self.launchpad_data.is_none()
            && !self.launchpad_loading
        {
            self.fetch_launchpad(false);
        }
        if matches!(self.launchpad_section, "All" | "WIPs") {
            self.refresh_repo_summaries();
        }
    }

    pub(crate) fn fetch_launchpad(&mut self, force: bool) {
        if self.launchpad_rx.is_some() || !self.any_host_enabled() {
            return;
        }
        if !force && self.launchpad_data.is_some() {
            return;
        }
        let (mut accounts, mut errors) = (Vec::new(), Vec::new());
        for host in self.enabled_hosts() {
            match self.saved_account(host) {
                Ok(account) => accounts.push(account),
                Err(error) => errors.push(error),
            }
        }
        if accounts.is_empty() {
            self.launchpad_error = Some(errors.join(" "));
            return;
        }
        self.launchpad_loading = true;
        self.launchpad_error = None;
        let (tx, rx) = mpsc::channel();
        self.launchpad_rx = Some(rx);
        std::thread::spawn(move || {
            let requests: Vec<_> =
                accounts.into_iter().map(|account| std::thread::spawn(move || account.launchpad())).collect();
            let mut data: Option<gitlab::GitLabLaunchpadData> = None;
            for request in requests {
                match request.join().unwrap_or_else(|_| Err("Could not load Launchpad data".into())) {
                    Ok(mut found) => {
                        errors.extend(found.problem.take());
                        match &mut data {
                            Some(data) => data.add(found),
                            None => data = Some(found),
                        }
                    }
                    Err(error) => errors.push(error),
                }
            }
            let _ = tx.send((data, (!errors.is_empty()).then(|| errors.join(" "))));
        });
    }

    pub(crate) fn select_launchpad_mr(&mut self, mr: gitlab::GitLabMergeRequest) {
        let key = mr.launchpad_key();
        let (host, project, iid) = (mr.host, mr.project_ref(), mr.iid);
        if self.launchpad_selected_mr.as_ref().is_none_or(|old| old.launchpad_key() != key) {
            self.launchpad_request_list = Default::default();
        }
        self.launchpad_selected_mr = Some(mr);
        if self.launchpad_mr_discussions_loading.as_deref() == Some(key.as_str()) {
            return;
        }
        // Nobody waits for the previous one any more.
        self.launchpad_mr_discussions_loading = None;
        self.launchpad_mr_discussions_rx = None;
        if self.launchpad_mr_discussions.contains_key(&key) || !project.is_known(host) {
            return;
        }
        let account = match self.saved_account(host) {
            Ok(account) => account,
            Err(error) => {
                self.launchpad_mr_discussions_error = Some((key, error));
                return;
            }
        };
        self.launchpad_mr_discussions_loading = Some(key.clone());
        self.launchpad_mr_discussions_error = None;
        let (tx, rx) = mpsc::channel();
        self.launchpad_mr_discussions_rx = Some(rx);
        std::thread::spawn(move || {
            let res = account.discussions(&project, iid);
            let _ = tx.send((key, res));
        });
    }

    pub(crate) fn clone_launchpad_mr_repo(&mut self, mr: &gitlab::GitLabMergeRequest) {
        let fallback_url = mr.clone_url_fallback();
        // A fork's branch is not in the repository being cloned.
        let source_branch = if mr.from_fork { String::new() } else { mr.source_branch.trim().to_string() };
        let (host, project) = (mr.host, mr.project_ref());
        self.dialog("Clone repository", &fallback_url);
        if let Some(d) = self.dialog.as_mut() {
            if !source_branch.is_empty() {
                d.clone_branch = Some(source_branch);
            }
        }
        // Upgrade the fallback HTTPS URL to the project's preferred clone URL (SSH/HTTP)
        // in the background if the user has not edited the URL field.
        if !project.is_known(host) {
            return;
        }
        let Ok(account) = self.saved_account(host) else {
            return;
        };
        let expected_fallback = fallback_url;
        let (tx, rx) = mpsc::channel();
        self.launchpad_clone_url_rx = Some(rx);
        std::thread::spawn(move || {
            let res = account
                .project(&project)
                .map(|project| project.preferred_clone_url().to_string());
            let _ = tx.send((expected_fallback, res));
        });
    }

    pub(crate) fn toggle_launchpad_pin(&mut self, key: String) {
        if let Some(pos) = self.session.launchpad_pinned.iter().position(|k| k == &key) {
            self.session.launchpad_pinned.remove(pos);
        } else {
            self.session.launchpad_pinned.push(key);
        }
        self.save();
    }

    pub(crate) fn toggle_launchpad_snooze(&mut self, key: String) {
        if let Some(pos) = self.session.launchpad_snoozed.iter().position(|k| k == &key) {
            self.session.launchpad_snoozed.remove(pos);
        } else {
            self.session.launchpad_snoozed.push(key);
        }
        self.save();
    }

    fn show_repository_management(&mut self) {
        self.editing = None;
        self.hovered_tab = None;
        self.settings = false;
        self.tab = "Repository Management".into();
        self.refresh_repo_summaries();
    }

    fn leave_repository_management(&mut self) -> bool {
        if self.real() {
            self.tab = "Graph".into();
        } else if let Some(tab) = self.open_doc_tabs().first() {
            self.tab = tab.key().into();
        } else {
            return false;
        }
        self.editing = None;
        self.hovered_tab = None;
        true
    }

    fn refresh_repo_summaries(&mut self) {
        if !self.session.preferences.show_wip_summary {
            return;
        }
        let mut all_paths: Vec<String> = self.session.paths.clone();
        for p in &self.session.open_tabs {
            if !all_paths.contains(p) {
                all_paths.push(p.clone());
            }
        }
        self.check_repo_summaries(all_paths);
    }

    /// True when the open repository can't be left yet: a draft is unsaved or a Git action is running.
    fn must_stay_in_repo(&mut self) -> bool {
        if self.task.is_some() {
            self.notice = "Wait for the current action to finish, then try again.".into();
            self.error = true;
            return true;
        }
        self.guard_draft()
    }

    fn close_repo_tab(&mut self, path: &str, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.repo.root == path && self.must_stay_in_repo() { return; }
        let closed_pos = self.session.open_tabs.iter().position(|p| p == path);
        if !path.is_empty() && closed_pos.is_some() {
            self.closed_tabs.retain(|p| p != path);
            self.closed_tabs.push(path.to_string());
        }
        self.session.open_tabs.retain(|p| p != path);
        self.tab_order.retain(|tab| !matches!(tab, WorkspaceTab::Repo(p) if p == path));
        let was_active = self.repo.root == path || self.session.active == path;
        if was_active {
            let next = if self.session.open_tabs.is_empty() {
                None
            } else {
                let idx = closed_pos
                    .unwrap_or(self.session.open_tabs.len())
                    .min(self.session.open_tabs.len() - 1);
                self.session.open_tabs.get(idx).cloned()
            };
            if let Some(next_path) = next {
                self.open(next_path);
            } else {
                self.park_repo();
                self.repo = git::Repo::default();
                self.session.active.clear();
                self.cancel_amend();
                self.selected = None;
                self.compare_commit = None;
                self.selected_stash = None;
                self.file.clear();
                self.diff.clear();
                self.comparison_data = None;
                self.file_editor = None;
                self.merge = None;
                self.file_history_state = None;
                self.blame_lines = None;
                self.commit_files.clear();
                self.all_commit_files = None;
                self.show_all_commit_files = false;
                self.commit_file_statuses.clear();
                self.commit_file_stats.clear();
                self.undo_stack.clear();
                self.redo_stack.clear();
                self.toolbar_prompt = None;
                self.pending_intent_after_add_remote = None;
                self.solo_branch = None;
                self.pinned_branch = None;
                self.hidden_branches.clear();
                self.gitlab_mrs.clear();
                self.gitlab_pipelines_by_sha.clear();
                self.gitlab_issues.clear();
                self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
                self.gitlab_repo_checked_root.clear();
                if self.in_repo_view() {
                    self.show_repository_management();
                }
            }
        }
        self.save();
        if closed_pos.is_some() {
            self.close_window_if_empty(window, cx);
        }
    }

    fn close_window_if_empty(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.ordered_tabs().is_empty() {
            let last_workspace = !cx.windows().iter().any(|handle| {
                *handle != window.window_handle() && handle.downcast::<App>().is_some()
            });
            self.save_closing_workspace(window, last_workspace);
            window.remove_window();
        }
    }

    fn save_closing_workspace(&mut self, window: &gpui::Window, last_workspace: bool) {
        self.save_draft();
        self.capture_window_bounds(window);
        if self.detached_window && last_workspace {
            let mut session = Session::load();
            self.session.workspace_window().apply(&mut session);
            session.additional_windows.clear();
            let _ = session.write(); // The window is gone, so nothing can be shown.
        } else {
            self.save();
        }
    }

    pub(crate) fn close_other_repo_tabs(&mut self, keep_path: &str) {
        if self.repo.root != keep_path && self.must_stay_in_repo() { return; }
        let to_close: Vec<String> = self
            .session
            .open_tabs
            .iter()
            .filter(|p| p.as_str() != keep_path)
            .cloned()
            .collect();
        for p in to_close {
            self.closed_tabs.retain(|c| c != &p);
            self.closed_tabs.push(p);
        }
        self.session.open_tabs.retain(|p| p == keep_path);
        self.tab_order.retain(|tab| !matches!(tab, WorkspaceTab::Repo(path) if path != keep_path));
        if self.repo.root != keep_path && !keep_path.is_empty() {
            self.open(keep_path.to_string());
        } else {
            self.save();
        }
    }

    pub(crate) fn close_repo_tabs_to_right(&mut self, path: &str) {
        let Some(pos) = self.session.open_tabs.iter().position(|p| p == path) else {
            return;
        };
        if pos + 1 >= self.session.open_tabs.len() {
            return;
        }
        if self.session.open_tabs[pos + 1..].contains(&self.repo.root) && self.must_stay_in_repo() { return; }
        let closed: Vec<String> = self.session.open_tabs.drain((pos + 1)..).collect();
        self.tab_order.retain(|tab| !matches!(tab, WorkspaceTab::Repo(path) if closed.contains(path)));
        let active_was_closed = closed
            .iter()
            .any(|p| p == &self.repo.root || p == &self.session.active);
        for p in closed {
            self.closed_tabs.retain(|c| c != &p);
            self.closed_tabs.push(p);
        }
        if active_was_closed && !path.is_empty() {
            self.open(path.to_string());
        } else {
            self.save();
        }
    }

    pub(crate) fn reopen_closed_tab(&mut self) {
        if !self.closed_tabs.is_empty() && self.must_stay_in_repo() { return; }
        while let Some(path) = self.closed_tabs.pop() {
            if std::path::Path::new(&path).exists() {
                self.open(path);
                return;
            }
        }
        self.notice = "No recently closed tab to reopen".into();
        self.error = false;
    }

    pub(crate) fn go_to_commit_sha(&mut self, sha: &str) {
        let short: String = sha.chars().take(7).collect();
        if let Some(idx) = self
            .repo
            .commits
            .iter()
            .position(|c| c.id == sha || c.id.starts_with(sha))
        {
            self.select_commit(idx);
            self.scroll_history_to_commit(idx);
            self.notice = format!("Jumped to commit {short}");
            self.error = false;
        } else {
            self.notice = format!("Commit {short} is not in the loaded graph");
            self.error = true;
        }
    }

    pub(crate) fn switch_repo_tab_by_offset(&mut self, delta: isize) {
        let len = self.session.open_tabs.len();
        if len < 2 {
            return;
        }
        let current = self
            .session
            .open_tabs
            .iter()
            .position(|p| p == &self.repo.root || p == &self.session.active)
            .unwrap_or(0);
        let next = ((current as isize + delta).rem_euclid(len as isize)) as usize;
        if let Some(target) = self.session.open_tabs.get(next).cloned() {
            if self.repo.root == target {
                self.settings = false;
                self.tab = "Graph".into();
            } else {
                self.open(target);
            }
        }
    }

    pub(crate) fn switch_repo_tab_index(&mut self, idx: usize) {
        if let Some(target) = self.session.open_tabs.get(idx).cloned() {
            if self.repo.root == target {
                self.settings = false;
                self.tab = "Graph".into();
            } else {
                self.open(target);
            }
        }
    }

    fn toggle_favorite(&mut self, path: &str) {
        if let Some(pos) = self.session.favorites.iter().position(|p| p == path) {
            self.session.favorites.remove(pos);
        } else {
            self.session.favorites.push(path.to_string());
        }
        self.save();
    }

    fn open_reflog(&mut self) {
        if !self.real() {
            self.notice = "Open a repository to view its reflog".into();
            return;
        }
        match git::reflog(&self.repo.root) {
            Ok(entries) => self.reflog_entries = Some(entries),
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    fn pick_apply_patch(&mut self) {
        if !self.real() {
            self.notice = "Open a repository to apply a patch".into();
            return;
        }
        self.pending_pick = Some(PendingPick::ApplyPatch);
    }

    pub(crate) fn launch_path_picker(&mut self, kind: PendingPick, cx: &mut Context<Self>) {
        if self.picker_active {
            return;
        }
        self.picker_active = true;
        let options = match kind {
            PendingPick::OpenRepo => gpui::PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Open Repository".into()),
            },
            PendingPick::InitRepo => gpui::PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Initialize Repository".into()),
            },
            PendingPick::CloneDest | PendingPick::WorktreeParent => gpui::PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Choose Folder".into()),
            },
            PendingPick::ApplyPatch => gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Apply Patch".into()),
            },
        };
        let rx = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let picked = rx
                .await
                .ok()
                .and_then(|res| res.ok())
                .flatten()
                .and_then(|mut paths| paths.drain(..).next());
            let _ = this.update(cx, |app, cx| {
                app.picker_active = false;
                if let Some(path) = picked {
                    let Some(path_str) = path.to_str().map(str::to_owned) else {
                        app.notice = "The selected path cannot be displayed as UTF-8.".into();
                        app.error = true;
                        cx.notify();
                        return;
                    };
                    match kind {
                        PendingPick::OpenRepo => {
                            app.settings = false;
                            app.dialog = None;
                            app.palette_open = false;
                            if git::is_own_git_repo_root(&path_str) {
                                app.open(path_str);
                            } else {
                                let is_empty_folder = std::fs::read_dir(&path_str)
                                    .ok()
                                    .is_some_and(|mut it| {
                                        it.all(|e| {
                                            e.ok()
                                                .is_some_and(|ent| ent.file_name() == ".DS_Store")
                                        })
                                    });
                                let msg = if is_empty_folder {
                                    format!(
                                        "\"{path_str}\" is an empty directory. Initialize a new Git repository here?"
                                    )
                                } else {
                                    format!(
                                        "\"{path_str}\" is not a Git repository yet. Initialize a new Git repository here?"
                                    )
                                };
                                app.dialog("Initialize existing folder", &msg);
                                if let Some(d) = &mut app.dialog {
                                    d.extra = path_str;
                                }
                            }
                        }
                        PendingPick::InitRepo => {
                            app.settings = false;
                            app.dialog = None;
                            app.palette_open = false;
                            let branch = app.session.preferences.default_branch_name.trim();
                            let args = if branch.is_empty() {
                                vec!["init".into()]
                            } else {
                                vec!["init".into(), "-b".into(), branch.to_string()]
                            };
                            app.start("Initialize repository", path_str, args, true);
                        }
                        PendingPick::CloneDest => {
                            if let Some(dialog) = app.dialog.as_mut() {
                                let folder = clone_repo_folder_name(&dialog.value);
                                let already_named = path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .is_some_and(|n| n.eq_ignore_ascii_case(&folder));
                                let final_path = if already_named { path } else { path.join(folder) };
                                dialog.extra = final_path.to_string_lossy().into();
                            }
                        }
                        PendingPick::WorktreeParent => app.set_worktree_parent(path_str),
                        PendingPick::ApplyPatch => {
                            app.action("Apply patch", &["apply", "--", &path_str]);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_interactive_rebase(&mut self, base: &str) {
        if !self.real() {
            return;
        }
        let context = (|| {
            let base = git::run(&self.repo.root, &["rev-parse", "--verify", "--end-of-options", &format!("{base}^{{commit}}")])?;
            let target = (git::current_branch(&self.repo.root), git::head_sha(&self.repo.root));
            let commits = git::rebase_commits(&self.repo.root, base.trim())?;
            let merges = git::merges_lost_by_rebase(&self.repo.root, base.trim())?;
            Ok((base.trim().to_string(), target, commits, merges))
        })();
        match context {
            Ok((base, target, commits, merges)) if !commits.is_empty() => {
                self.rebase_list.reset(commits.len());
                self.interactive_rebase = Some(InteractiveRebaseState {
                    base, target, merges, root: self.repo.root.clone(),
                    steps: commits
                        .into_iter()
                        .map(|(sha, subject)| RebaseStep {
                            action: "pick",
                            sha,
                            new_message: subject.clone(),
                            subject,
                        })
                        .collect(),
                });
            }
            Ok(_) => {
                self.notice = "No commits found between that commit and HEAD".into();
                self.error = false;
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    fn execute_interactive_rebase(&mut self) {
        if !self.real() || self.busy() {
            return;
        }
        if let Some(state) = &self.interactive_rebase {
            if let Some(first_kept) = state.steps.iter().find(|s| s.action != "drop") {
                if matches!(first_kept.action, "squash" | "fixup") {
                    self.notice = "The first non-dropped commit cannot be squash or fixup.".into();
                    self.error = true;
                    return;
                }
            }
            if state
                .steps
                .iter()
                .any(|s| s.action == "reword" && s.new_message.trim().is_empty())
            {
                self.notice = "Enter a commit message for each reword step.".into();
                self.error = true;
                return;
            }
        }
        let Some(state) = self.interactive_rebase.take() else {
            return;
        };
        if matches!(self.editing, Some(Field::RebaseReword(_))) {
            self.editing = None;
        }
        if state.root != self.repo.root {
            self.notice = "The active repository changed. Reopen the rebase editor.".into();
            self.error = true;
            return;
        }
        self.start_git_task(
            "Interactive rebase", state.root.clone(), vec![], true, 0, None, Some(state),
        );
    }

    fn solo_branch(&mut self, branch: &str, remote: bool) {
        if !self.real() {
            return;
        }
        if self.solo_branch.as_ref().is_some_and(|(b, _)| b == branch) {
            self.solo_branch = None;
            self.notice = format!("Stopped soloing {branch}");
            self.error = false;
            return;
        }
        let limit = self.repo.commits.len().max(2000);
        match git::branch_commit_ids(&self.repo.root, &Self::branch_ref(branch, remote), limit) {
            Ok(ids) => {
                self.branch_filter_refs.insert(branch.to_string(), Self::branch_ref(branch, remote));
                self.solo_branch = Some((branch.to_string(), ids));
                self.notice = format!("Soloing branch {branch}");
                self.error = false;
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    fn toggle_pin_branch(&mut self, branch: &str, remote: bool) {
        if !self.real() {
            return;
        }
        if self.pinned_branch.as_ref().is_some_and(|(b, _)| b == branch) {
            self.pinned_branch = None;
            self.graph_cache = None;
            self.notice = format!("Unpinned branch {branch}");
            self.error = false;
            return;
        }
        let reference = Self::branch_ref(branch, remote);
        match git::head_of_ref(&self.repo.root, &reference) {
            Some(sha) => {
                self.branch_filter_refs.insert(branch.to_string(), reference);
                self.pinned_branch = Some((branch.to_string(), sha));
                self.graph_cache = None;
                self.notice = format!("Pinned branch {branch} to left");
                self.error = false;
            }
            None => {
                self.notice = format!("Could not resolve branch {branch}");
                self.error = true;
            }
        }
    }

    fn branch_ref(branch: &str, remote: bool) -> String {
        let namespace = if remote { "remotes" } else { "heads" };
        format!("refs/{namespace}/{branch}")
    }

    fn toggle_hide_branch(&mut self, branch: &str, remote: bool) {
        if !self.real() {
            return;
        }
        if self.hidden_branches.remove(branch).is_some() {
            self.notice = format!("Showing branch {branch}");
            self.error = false;
            return;
        }
        let limit = self.repo.commits.len().max(2000);
        match git::branch_exclusive_commit_ids(&self.repo.root, &Self::branch_ref(branch, remote), limit) {
            Ok(ids) => {
                self.branch_filter_refs.insert(branch.to_string(), Self::branch_ref(branch, remote));
                self.hidden_branches.insert(branch.to_string(), ids);
                self.notice = format!("Hid branch {branch}");
                self.error = false;
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    pub(crate) fn hide_all_branches(&mut self, remote: bool) {
        if !self.real() {
            return;
        }
        let branches: Vec<String> = if remote {
            self.repo.remote_branches.clone()
        } else {
            self.repo.branches.clone()
        };
        let count = branches.len();
        for branch in branches {
            self.branch_filter_refs.insert(branch.clone(), Self::branch_ref(&branch, remote));
            self.hidden_branches.entry(branch).or_default();
        }
        // Finding the commits takes a while when there are many branches.
        self.refresh_branch_filters();
        self.notice = format!(
            "Hid {} {} branch{}",
            count,
            if remote { "remote" } else { "local" },
            if count == 1 { "" } else { "es" }
        );
        self.error = false;
    }

    pub(crate) fn show_all_branches(&mut self, remote: bool) {
        if remote {
            for branch in &self.repo.remote_branches {
                self.hidden_branches.remove(branch);
            }
            self.notice = "Showing all remote branches".into();
        } else {
            for branch in &self.repo.branches {
                self.hidden_branches.remove(branch);
            }
            self.notice = "Showing all local branches".into();
        }
        self.error = false;
    }

    pub(crate) fn maximize_sidebar_section(&mut self, section: &str) {
        let key: &'static str = match section {
            "LOCAL" => "LOCAL",
            "REMOTE" => "REMOTE",
            "TAGS" => "TAGS",
            "STASHES" => "STASHES",
            "SUBMODULES" => "SUBMODULES",
            "WORKTREES" => "WORKTREES",
            _ => return,
        };
        self.ref_filter.clear();
        self.sidebar_sections.clear();
        self.sidebar_sections.insert(key);
        if key == "LOCAL" {
            self.collapsed_tree_folders
                .retain(|k| !k.starts_with("sb-local:"));
        } else if key == "REMOTE" {
            self.collapsed_tree_folders
                .retain(|k| !k.starts_with("sb-remote:"));
        }
        self.notice = format!("Maximized {key} section");
        self.error = false;
    }

    fn open_repo_stats(&mut self) {
        if !self.real() {
            self.notice = "Open a repository to view statistics".into();
            return;
        }
        match git::contributors(&self.repo.root) {
            Ok(list) => self.stats_contributors = Some(list),
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    fn toggle_command_palette(&mut self) {
        self.palette_open = !self.palette_open;
        if self.palette_open {
            self.branch_menu_open = false;
            self.pull_menu_open = false;
            self.commit_menu = None;
            self.actions_open = false;
            self.palette_query.clear();
            self.palette_selected = 0;
            self.editing = Some(Field::PaletteQuery);
            self.cursor = 0;
            self.selection_anchor = 0;
        } else if self.editing == Some(Field::PaletteQuery) {
            self.editing = None;
        }
    }

    fn open_grep(&mut self) {
        if !self.real() {
            self.notice = "Open a repository to search files".into();
            return;
        }
        if self.grep_root != self.repo.root {
            self.grep_root = self.repo.root.clone();
            self.grep_results.clear();
            self.grep_searched = None;
            self.grep_rx = None;
        }
        self.grep_open = true;
        self.editing = Some(Field::GrepQuery);
        self.cursor = self.grep_query.len();
        self.selection_anchor = self.cursor;
    }

    fn run_grep(&mut self) {
        if !self.real() {
            return;
        }
        let (root, query) = (self.repo.root.clone(), self.grep_query.clone());
        if self.grep_rx.as_ref().is_some_and(|search| search.query == query) {
            return;
        }
        self.grep_root = root.clone();
        self.grep_rx = None;
        let (search, cancel) = (query.clone(), git::Cancel::default());
        let stoppable = cancel.clone();
        let search = move || {
            stoppable.watch_this_thread();
            git::grep_files(&root, &search)
        };
        match soon(search) {
            Ok(results) => self.show_grep_results(query, results),
            Err(rx) => self.grep_rx = Some(GrepSearch { query, rx, cancel }),
        }
    }

    fn show_grep_results(&mut self, query: String, results: Result<GrepResults, String>) {
        match results {
            Ok(results) => {
                self.grep_results = results;
                self.grep_searched = Some(query).filter(|query| !query.trim().is_empty());
                self.error = false;
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    /// Shows the results of a search that took longer, unless it was closed in the meantime.
    pub(crate) fn poll_grep(&mut self) -> bool {
        let Some(search) = &self.grep_rx else { return false };
        let results = match search.rx.try_recv() {
            _ if !self.grep_open || self.grep_root != self.repo.root => {
                self.grep_rx = None;
                return true;
            }
            Err(mpsc::TryRecvError::Empty) => return false,
            Ok(results) => results,
            Err(mpsc::TryRecvError::Disconnected) => Err("The search stopped unexpectedly.".into()),
        };
        let query = search.query.clone();
        self.grep_rx = None;
        self.show_grep_results(query, results);
        true
    }

    fn open_git_config(&mut self) {
        if !self.real() {
            self.notice = "Open a repository to view its Git config".into();
            return;
        }
        match git::list_local_config(&self.repo.root) {
            Ok(entries) => self.git_config_entries = Some(entries),
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    fn load_commit_template(&mut self) {
        if !self.real() {
            return;
        }
        match git::read_commit_template(&self.repo.root) {
            Some((summary, desc)) => {
                let is_empty = self.summary.trim().is_empty() && self.description.trim().is_empty();
                if !is_empty && (&self.summary, &self.description) != (&summary, &desc) {
                    self.notice = "Clear the commit message before loading the template.".into();
                    self.error = true;
                    return;
                }
                self.summary = summary;
                self.description = desc;
                self.notice = "Loaded commit.template".into();
                self.error = false;
            }
            None => {
                self.notice = "No commit.template configured in Git".into();
                self.error = false;
            }
        }
    }

    fn compare_commit_with_working_dir(&mut self, commit_id: &str) {
        if !self.real() {
            return;
        }
        match git::run(&self.repo.root, &["diff", "--stat", "--no-ext-diff", "--no-textconv", "--no-color", "--end-of-options", commit_id, "--"]) {
            Ok(out) => {
                let short = &commit_id[..commit_id.len().min(7)];
                let body = if out.trim().is_empty() {
                    format!("No differences between {short} and the working directory.")
                } else {
                    format!("Working directory vs {short}:\n\n{out}")
                };
                self.dialog("Details", &body);
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    pub(crate) fn compare_ref_with_head(&mut self, ref_name: &str) {
        if !self.real() {
            return;
        }
        let spec = format!("{ref_name}^{{commit}}");
        match git::run(&self.repo.root, &["rev-parse", "--verify", "--end-of-options", &spec]) {
            Ok(sha) => {
                let sha = sha.trim().to_string();
                self.compare_commit_with_head(&sha);
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    fn compare_commit_with_head(&mut self, commit_id: &str) {
        if !self.real() {
            return;
        }
        if let Some(head_sha) = git::head_sha(&self.repo.root) {
            if head_sha == commit_id {
                self.notice = "Selected ref points to the same commit as HEAD".into();
                self.error = false;
                return;
            }
            let head_idx = self.repo.commits.iter().position(|c| c.id == head_sha);
            let target_idx = self
                .repo
                .commits
                .iter()
                .position(|c| c.id == commit_id || c.id.starts_with(commit_id));
            if let (Some(h_idx), Some(t_idx)) = (head_idx, target_idx) {
                self.tab = "Graph".into();
                self.settings = false;
                self.compare_commit = None;
                self.selected = Some(h_idx);
                self.toggle_compare_commit(t_idx);
                self.scroll_history_to_commit(t_idx);
                return;
            }
        }
        match git::compare_revisions(&self.repo.root, commit_id, "HEAD") {
            Ok(out) => {
                let short = &commit_id[..commit_id.len().min(7)];
                let body = if out.trim().is_empty() {
                    format!("No differences between {short} and HEAD.")
                } else {
                    format!("Diff summary {short}..HEAD:\n\n{out}")
                };
                self.dialog("Details", &body);
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }
    fn load_older_commits(&mut self) {
        if self.task.is_some() || !self.repo.has_more_commits {
            return;
        }
        let mut repo = self.repo.clone();
        let limit = repo.commits.len() + git::HISTORY_PAGE_SIZE;
        let (tx, rx) = mpsc::channel();
        self.notice = "Loading older commits".into();
        self.error = false;
        std::thread::spawn(move || {
            let result = git::history(&repo.root, limit).map(|(commits, has_more)| {
                repo.commits = commits;
                repo.has_more_commits = has_more;
                (String::new(), Ok(Some(repo)))
            });
            let _ = tx.send(result);
        });
        self.task = Some(Task {
            rx,
            label: "Load older commits".into(),
            command: format!("git log --max-count={limit}"),
            history_only: true,
            undo_before: None,
            undo_direction: 0,
            saved: None,
            retry_ctx: None,
            toast: None,
            cancel: None,
            request: None,
            aside: None,
            split: None,
        });
    }

    /// Selects the commit of a full ref, such as `refs/heads/main`.
    pub(crate) fn jump_to_ref(&mut self, ref_name: &str) {
        if !self.real() {
            return;
        }
        let target_spec = format!("{ref_name}^{{commit}}");
        let commit = git::run(&self.repo.root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &target_spec]);
        let index = commit
            .as_ref()
            .ok()
            .and_then(|sha| self.repo.commits.iter().position(|c| c.id == sha.trim()));
        if let Some(index) = index {
            self.select_commit(index);
            self.scroll_history_to_commit(index);
            return;
        }
        let name = ref_name.splitn(3, '/').last().unwrap_or(ref_name);
        self.notice = if commit.is_err() {
            format!("{name} no longer points to a commit. Refresh the repository.")
        } else if self.repo.has_more_commits {
            format!("Load older commits to find {name}")
        } else {
            format!("The commit of {name} is not in the loaded history")
        };
        self.error = true;
    }

    fn select_parent(&mut self, parent: &str) {
        if let Some(index) = self
            .repo
            .commits
            .iter()
            .position(|commit| commit.id == parent)
        {
            self.select_commit(index);
            self.scroll_history_to_commit(index);
        } else {
            self.notice = if self.repo.has_more_commits {
                "Load older commits to find this parent".into()
            } else {
                "This parent is unavailable in the local history".into()
            };
            self.error = true;
        }
    }

    fn action(&mut self, label: &str, args: &[&str]) {
        if label == "Force push (with lease)" {
            if let [.., "--", remote, spec] = args {
                self.dialog("Review force push", &format!("{remote}\n{spec}"));
                if let Some(d) = self.dialog.as_mut() {
                    d.push_args = args.iter().map(|s| s.to_string()).collect();
                }
            }
            return;
        }
        self.run_reviewed_action(label, args);
    }

    fn run_reviewed_action(&mut self, label: &str, args: &[&str]) {
        if args.first() != Some(&"fetch") && self.busy() {
            return;
        }
        if !self.real() {
            self.notice = "Open a repository to use Git actions".into();
            return;
        }
        let actual: Vec<String> = if label.starts_with("Unstage") && !self.repo.has_head {
            let path = if matches!(label, "Unstage file" | "Unstage folder") {
                args.last().copied().unwrap_or(".")
            } else {
                "."
            };
            // "-f" also covers files edited after they were staged. The files themselves stay.
            ["rm", "--cached", "-f", "--ignore-unmatch", "-r", "--", path]
                .iter()
                .map(|s| s.to_string())
                .collect()
        } else {
            args.iter().map(|s| s.to_string()).collect()
        };
        // Git refuses to check out a branch twice, so offer the worktree that has it.
        if let ["switch", "--", branch] = args {
            if let Some(tree) = self.worktree_using(branch) {
                let kind = if tree.missing { "Remove worktree" } else { "Open worktree" };
                let path = tree.path.clone();
                return self.dialog(kind, &path);
            }
        }
        let mut actual = actual;
        if actual.first().is_some_and(|arg| arg == "stash") {
            if let Some((selector, commit)) = &self.selected_stash {
                if actual.iter().skip(2).any(|arg| arg == selector)
                    && self.repo.stash_id(selector) != Some(commit.id.as_str())
                {
                    self.notice = "The selected stash changed. Reopen it before continuing.".into();
                    self.error = true;
                    return;
                }
            }
        }
        if label == "Unstage all" && self.repo.has_head {
            actual = ["reset", "HEAD", "--", "."].map(String::from).to_vec();
        }
        if actual.iter().any(|arg| arg == "--")
            && matches!(actual.first().map(String::as_str), Some("add" | "reset" | "restore" | "rm" | "checkout"))
        {
            actual.insert(0, "--literal-pathspecs".into());
        }
        if actual.first().is_some_and(|arg| arg == "switch") {
            actual.splice(1..1, ["--no-overwrite-ignore".into(), "--no-guess".into(), "--no-recurse-submodules".into()]);
        }
        self.start(label, self.repo.root.clone(), actual, true);
    }
    pub(crate) fn show_toast(
        &mut self,
        variant: ToastVariant,
        title: impl Into<String>,
        content: impl Into<String>,
        duration_ms: u64,
    ) {
        let mut toasts = std::mem::take(&mut self.toasts);
        toasts.retain(|toast| toast.variant != ToastVariant::Loading || self.is_progress_toast(toast.id));
        self.toasts = toasts;
        self.push_toast(variant, title, content, duration_ms);
    }

    fn push_toast(
        &mut self,
        variant: ToastVariant,
        title: impl Into<String>,
        content: impl Into<String>,
        duration_ms: u64,
    ) -> u64 {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(ToastNotification {
            id,
            variant,
            title: title.into(),
            content: content.into(),
            created_at: std::time::Instant::now(),
            duration_ms,
        });
        if self.toasts.len() > 3 {
            // One with a button is the only way to its action.
            let offered = self.ai_suggestion.as_ref().map(|suggestion| suggestion.toast_id);
            let plain = |toast: &ToastNotification| !self.is_progress_toast(toast.id) && Some(toast.id) != offered;
            self.toasts.remove(self.toasts.iter().position(plain).unwrap_or(0));
        }
        id
    }

    fn record_action_toast(&mut self, label: &str, command: &str, out: &str) {
        let branch = if self.repo.branch.trim().is_empty() {
            "HEAD".to_string()
        } else {
            self.repo.branch.trim().to_string()
        };
        let remote = self.primary_remote();
        let first_line = out.trim().lines().next().unwrap_or("").trim();
        match label {
            "Push" | "Force push (with lease)" | "Set upstream & push" => {
                let detail = git::branch_upstream(&self.repo.root, &branch)
                    .map(|(r, rb)| {
                        if rb == branch {
                            format!("{branch} to {r}")
                        } else {
                            format!("{branch} to {r}/{rb}")
                        }
                    })
                    .unwrap_or_else(|| format!("{branch} to {remote}"));
                self.show_toast(
                    ToastVariant::Success,
                    "Pushed Successfully",
                    detail,
                    5_000,
                );
            }
            "Push tag" | "Push all tags" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Pushed Successfully",
                    format!("Tags pushed to {remote}"),
                    5_000,
                );
            }
            "Delete remote branch" | "Delete remote tag" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Deleted Successfully",
                    format!("{label} on {remote}"),
                    5_000,
                );
            }
            "Pull" | "Pull (ff-only)" | "Pull (rebase)" => {
                if out.contains("Already up to date") || out.contains("Already up-to-date") {
                    self.show_toast(
                        ToastVariant::Info,
                        "Already Up to Date",
                        format!("No merge necessary. Branch {branch} was not moved."),
                        4_500,
                    );
                } else {
                    let detail = git::branch_upstream(&self.repo.root, &branch)
                        .map(|(r, rb)| format!("{r}/{rb} into {branch}"))
                        .unwrap_or_else(|| format!("Updated {branch} from {remote}"));
                    self.show_toast(
                        ToastVariant::Success,
                        "Pulled Successfully",
                        detail,
                        5_000,
                    );
                }
            }
            "Fetch" | "Fetch All" | "Fetch remote" => {
                let detail = if first_line.is_empty() {
                    format!("Fetched latest refs from {remote}")
                } else {
                    first_line.to_string()
                };
                self.show_toast(
                    ToastVariant::Success,
                    "Fetched Successfully",
                    detail,
                    4_000,
                );
            }
            "Set Upstream" => {
                let detail = git::branch_upstream(&self.repo.root, &branch)
                    .map(|(r, rb)| format!("{branch} to {r}/{rb}"))
                    .unwrap_or_else(|| format!("{branch} to {remote}"));
                self.show_toast(
                    ToastVariant::Success,
                    "Upstream Set Successfully",
                    detail,
                    4_500,
                );
            }
            "Commit" => {
                let subj = self
                    .repo
                    .commits
                    .first()
                    .map(|c| c.subject.as_str())
                    .unwrap_or("Created commit");
                self.show_toast(
                    ToastVariant::Success,
                    "Commits created successfully",
                    format!("{branch}: {subj}"),
                    4_000,
                );
            }
            "Create branch" | "Create tag" | "Create annotated tag" | "Stash branch" => {
                let created = command
                    .split_whitespace()
                    .last()
                    .unwrap_or(&branch)
                    .to_string();
                self.show_toast(
                    ToastVariant::Success,
                    "Created Successfully",
                    created,
                    4_000,
                );
            }
            "Checkout" | "Checkout branch" | "Checkout remote branch" | "Checkout commit"
            | "Checkout tag" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Checkout Successful",
                    format!("Checked out {branch}"),
                    3_500,
                );
            }
            "Merge" | "Merge branch" | "Fast-forward" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Merged Successfully",
                    if first_line.is_empty() {
                        format!("Merged into {branch}")
                    } else {
                        first_line.to_string()
                    },
                    4_500,
                );
            }
            "Rebase" | "Rebase branch" | "Interactive rebase" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Rebase Successful",
                    format!("Rebased {branch}"),
                    4_500,
                );
            }
            "Save stash" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Uncommitted Changes Stashed",
                    format!("Saved working tree changes on {branch}"),
                    4_000,
                );
            }
            "Pop stash" | "Apply stash" | "Drop stash" | "Clear stashes" => {
                self.show_toast(
                    ToastVariant::Success,
                    format!("{label} Successful"),
                    if first_line.is_empty() {
                        format!("Updated stashes on {branch}")
                    } else {
                        first_line.to_string()
                    },
                    4_000,
                );
            }
            "Delete branch" | "Force delete branch" | "Delete tag" => {
                let target = command.split_whitespace().last().unwrap_or("");
                self.show_toast(
                    ToastVariant::Success,
                    format!("Deleted: {target}"),
                    format!("{label} completed"),
                    4_000,
                );
            }
            "Delete branches" => {
                let deleted = command.split_whitespace().count().saturating_sub(4);
                self.show_toast(
                    ToastVariant::Success,
                    if deleted == 1 { "Deleted 1 branch".into() } else { format!("Deleted {deleted} branches") },
                    "The Git Console lists their last commits.",
                    6_000,
                );
            }
            "Rename branch" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Rename Successful",
                    format!("Branch renamed to {branch}"),
                    4_000,
                );
            }
            "Cherry-pick" | "Cherry-pick (no commit)" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Cherry pick Successful",
                    format!("Applied to {branch}"),
                    4_000,
                );
            }
            "Revert" | "Revert (no commit)" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Revert Successful",
                    format!("Reverted on {branch}"),
                    4_000,
                );
            }
            "Reset Soft" | "Reset Mixed" | "Reset Hard" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Reset Successful",
                    format!("{label} on {branch}"),
                    4_000,
                );
            }
            "Add remote" | "Edit remote URL" | "Remove remote" => {
                self.show_toast(
                    ToastVariant::Success,
                    format!("{label} Successful"),
                    "Updated remotes for repository".to_string(),
                    4_000,
                );
            }
            "Refresh" if std::mem::take(&mut self.manual_refresh_toast) => {
                self.show_toast(
                    ToastVariant::Success,
                    "Repository Refreshed",
                    format!("{} ({branch})", git::name(&self.repo.root)),
                    3_000,
                );
            }
            "Clone repository" => {
                self.show_toast(
                    ToastVariant::Success,
                    "Cloned Successfully",
                    self.repo.root.clone(),
                    5_000,
                );
            }
            _ => {}
        }
    }

    fn start_gitlab_refresh_toast(&mut self, initial_msg: impl Into<String>) {
        if let Some(prev) = self.gitlab_refresh_progress.take() {
            self.toasts.retain(|t| t.id != prev.toast_id);
        }
        let toast_id = self.push_toast(
            ToastVariant::Loading,
            format!("Refreshing {}…", self.repo_host().unwrap_or_default().name()),
            initial_msg,
            30_000,
        );
        self.gitlab_refresh_progress = Some(GitLabRefreshProgress {
            toast_id,
            mrs_done: false,
            pipelines_done: false,
            issues_done: false,
            error: None,
        });
    }

    /// Ticks off one part of a refresh. A failure is named when all are done.
    pub(crate) fn finish_refresh_part(&mut self, error: Option<String>, part: impl FnOnce(&mut GitLabRefreshProgress)) {
        if let Some(progress) = self.gitlab_refresh_progress.as_mut() {
            part(progress);
            if progress.error.is_none() {
                progress.error = error;
            }
        }
        self.update_gitlab_refresh_toast();
    }

    fn update_gitlab_refresh_toast(&mut self) {
        let Some(prog) = self.gitlab_refresh_progress.clone() else {
            return;
        };
        let host = self.repo_host().unwrap_or_default();
        let (requests, pipelines) = match host {
            GitHost::GitLab => ("MRs", "pipelines"),
            GitHost::GitHub => ("PRs", "workflow runs"),
        };
        if prog.mrs_done && prog.pipelines_done && prog.issues_done {
            self.gitlab_refresh_progress = None;
            let mr_n = self.gitlab_mrs.len();
            let pipe_n: usize = self.gitlab_pipelines_by_sha.values().map(Vec::len).sum();
            let issue_n = self.gitlab_issues.len();
            let mut summary = format!("{mr_n} {requests} · {pipe_n} {pipelines} · {issue_n} issues");
            let failed = prog.error.is_some();
            if let Some(err) = prog.error {
                summary.push_str(&format!(" ({err})"));
            }
            self.toasts.retain(|t| t.id != prog.toast_id);
            let (variant, title) = if failed { (ToastVariant::Warning, "Partly Refreshed") } else { (ToastVariant::Success, "Refreshed") };
            self.push_toast(variant, format!("{} {title}", host.name()), summary.clone(), if failed { 5000 } else { 3500 });
            self.notice = format!("{} refreshed · {summary}", host.name());
            self.error = false;
            return;
        }
        let parts = [(requests, prog.mrs_done), (pipelines, prog.pipelines_done), ("issues", prog.issues_done)]
            .map(|(name, done)| format!("{name}{}", if done { " ✓" } else { "…" }));
        let status = parts.join(" · ");
        if let Some(t) = self.toasts.iter_mut().find(|t| t.id == prog.toast_id) {
            t.content = status;
        }
    }

    fn fail_gitlab_refresh_toast(&mut self, err: String) {
        if let Some(prog) = self.gitlab_refresh_progress.take() {
            self.toasts.retain(|t| t.id != prog.toast_id);
            self.push_toast(ToastVariant::Error, format!("{} Refresh Failed", self.repo_host().unwrap_or_default().name()), err.clone(), 5000);
            self.notice = err;
            self.error = true;
        }
    }

    pub(crate) fn refresh_workspace(&mut self) {
        if self.tab == "Launchpad" {
            self.fetch_launchpad(true);
            self.refresh_repo_summaries();
            self.notice = "Refreshing Launchpad…".into();
            self.error = false;
            return;
        }
        let (refresh_summaries, refresh_repo) = refresh_plan(&self.tab, self.real());
        if refresh_summaries {
            self.refresh_repo_summaries();
        }
        if !refresh_repo {
            if refresh_summaries {
                self.notice = "Refreshed repository list".into();
                self.error = false;
            }
            return;
        }
        self.repo_watch_failed = None;
        if let Some(watcher) = &self.repo_watcher {
            watcher.refresh_ignored();
        }
        self.manual_refresh_toast = true;
        self.action("Refresh", &[]);
    }

    fn dialog(&mut self, kind: &str, value: &str) {
        if kind == "Add worktree" {
            return self.open_worktree_form(value);
        }
        let removal = (kind == "Remove worktree").then(|| git::worktree_removal(&self.repo.root, value));
        let needs_force = matches!(&removal, Some(Ok(removal)) if removal.needs_force);
        let value = if kind == "Discard all changes" {
            "Discard all staged, unstaged, and untracked changes in this repository? This cannot be undone."
        } else {
            value
        };
        let mut clone_source_tab = "URL";
        if kind == "Clone repository" {
            for host in GitHost::ALL {
                self.load_account_status(host);
            }
            let connected = GitHost::ALL.into_iter().find(|host| self.account(*host).has_saved_token);
            if let Some(host) = connected.filter(|_| value.trim().is_empty()) {
                self.browse_host_if_needed(host, "");
                clone_source_tab = host.name();
            }
        }
        let auto_focus = if clone_source_tab != "URL" {
            false
        } else {
            matches!(
                kind,
                "Create branch"
                    | "Create branch at commit"
                    | "Create branch from stash"
                    | "Rename branch"
                    | "Create tag"
                    | "Create tag at commit"
                    | "Add remote"
                    | "Edit remote URL"
                    | "Add submodule"
                    | "Add to .gitignore"
                    | "Save stash"
                    | "Edit stash message"
                    | "Clone repository"
                    | "Merge branch"
                    | "Git Credentials"
            )
        };
        let history_target = matches!(
            kind,
            "Reset Hard" | "Reset Mixed" | "Reset Soft" | "Drop commit" | "Discard all changes"
                | "Merge branch" | "Rebase onto branch" | "Cherry-pick commit" | "Revert commit"
                | "Skip commit" | "Abort operation" | "Abort conflicted changes" | "Pull (rebase)"
        )
            .then(|| (git::current_branch(&self.repo.root).unwrap_or_else(|| "Detached HEAD".into()), git::head_sha(&self.repo.root)));
        let pending_operation = if matches!(kind, "Skip commit" | "Abort operation") {
            self.repo.pending_operation
        } else {
            None
        };
        let tag_target = self
            .selected
            .filter(|_| kind == "Create tag at commit")
            .and_then(|index| self.repo.commits.get(index))
            .map(|commit| commit.id.clone());
        let stash_snapshot = matches!(kind,
            "Apply stash" | "Pop stash" | "Drop stash" | "Clear all stashes" | "Create branch from stash")
            .then(|| self.repo.stash_ids.clone());
        let remote_branch_target = (kind == "Delete remote branch").then(|| {
            let (remote, source) = git::remote_branch_target(&self.repo.root, value)?;
            let tracking = format!("refs/remotes/{value}");
            let tip = git::head_of_ref(&self.repo.root, &tracking)
                .ok_or("The tracking branch has disappeared. Fetch before trying again.")?;
            Ok((remote, source, tip))
        });
        let reference = match kind {
            "Delete branch" | "Force delete branch" => Some(format!("refs/heads/{value}")),
            "Delete tag" | "Delete tag from remote" => Some(format!("refs/tags/{value}")),
            _ => None,
        };
        let ref_snapshot = reference.map(|reference| {
            let tip = git::head_of_ref(&self.repo.root, &reference);
            (reference, tip)
        });
        let discard_file_snapshot = (kind == "Discard file changes")
            .then(|| git::DiscardFileSnapshot::read(&self.repo.root, value));
        self.dialog = Some(Dialog {
            preview: match removal {
                Some(removal) => Some(removal.map(|removal| removal.text)),
                None => git::impact(&self.repo.root, kind, value),
            },
            needs_force,
            history_target,
            pending_operation,
            tag_target,
            ref_snapshot,
            discard_file_snapshot,
            stash_snapshot,
            remote_branch_target,
            repository: Some(self.repo.root.clone()),
            kind: kind.into(),
            value: value.into(),
            clone_source_tab,
            ..Dialog::default()
        });
        if matches!(kind, "Pop stash" | "Delete branch") {
            self.apply_confirmation_preference(kind);
        }
        if clone_source_tab != "URL" {
            self.editing = Some(Field::CloneRepoSearch);
            self.cursor = 0;
            self.selection_anchor = 0;
        } else if auto_focus {
            self.editing = Some(Field::Value);
            self.cursor = value.len();
            self.selection_anchor = value.len();
        }
    }
    pub(crate) fn checkout_remote_branch(&mut self, remote_ref: &str) {
        let (remote, source) = match git::remote_branch_target(&self.repo.root, remote_ref) {
            Ok(target) => target,
            Err(error) => {
                self.notice = error;
                self.error = true;
                return;
            }
        };
        let branch = source.strip_prefix("refs/heads/").unwrap_or(&source);
        if branch.is_empty() || branch.starts_with('-') {
            self.notice = "Invalid remote branch name.".into();
            self.error = true;
            return;
        }
        let tracking = format!("refs/remotes/{remote_ref}");
        let local_exists =
            git::head_of_ref(&self.repo.root, &format!("refs/heads/{branch}")).is_some();
        match git::branch_upstream(&self.repo.root, branch) {
            Some((upstream_remote, upstream_branch))
                if local_exists && upstream_remote == remote && upstream_branch == branch =>
            {
                self.action("Checkout branch", &["switch", "--", branch]);
            }
            _ => self.action("Checkout remote branch", &["switch", "--track", "-c", branch, "--", &tracking]),
        }
    }

    pub(crate) fn remote_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for line in &self.repo.remotes {
            if let Some(name) = line.split_whitespace().next() {
                if !name.is_empty() && !names.iter().any(|n| n == name) {
                    names.push(name.to_string());
                }
            }
        }
        if let Some(pos) = names.iter().position(|n| n == "origin") {
            if pos > 0 {
                let origin = names.remove(pos);
                names.insert(0, origin);
            }
        }
        names
    }

    pub(crate) fn primary_remote(&self) -> String {
        self.remote_names()
            .into_iter()
            .next()
            .unwrap_or_else(|| "origin".to_string())
    }

    pub(crate) fn open_set_upstream_prompt(
        &mut self,
        branch: &str,
        intent: UpstreamPromptIntent,
    ) {
        if !self.real() {
            return;
        }
        let branch = branch.trim().to_string();
        if branch.is_empty() || branch == "HEAD" || branch == "Detached HEAD" {
            self.notice = match intent {
                UpstreamPromptIntent::Pull(_) => "Switch to a local branch before pulling.",
                UpstreamPromptIntent::SetUpstreamOnly => {
                    "Switch to a local branch before setting an upstream."
                }
                _ => "Switch to a local branch before pushing.",
            }
            .into();
            self.error = true;
            return;
        }
        let remotes = self.remote_names();
        if remotes.is_empty() {
            let op = match intent {
                UpstreamPromptIntent::Pull(_) => "pull",
                _ => "push",
            };
            self.pending_intent_after_add_remote = Some((branch, intent));
            self.toolbar_prompt = Some(ToolbarPrompt::NoRemote { op });
            return;
        }
        let (default_remote, default_branch) =
            git::branch_upstream(&self.repo.root, &branch).unwrap_or_else(|| {
                (
                    remotes
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "origin".to_string()),
                    branch.clone(),
                )
            });
        let remote = if remotes.iter().any(|r| r == &default_remote) {
            default_remote
        } else {
            remotes[0].clone()
        };
        self.upstream_branch_input = default_branch;
        self.cursor = self.upstream_branch_input.len();
        self.selection_anchor = 0;
        self.editing = Some(Field::UpstreamBranch);
        self.toolbar_prompt = Some(ToolbarPrompt::SetUpstream {
            local_branch: branch,
            remote,
            remote_dropdown_open: false,
            intent,
            error: None,
        });
    }

    pub(crate) fn submit_toolbar_prompt(&mut self) {
        if !self.real() || self.busy() {
            return;
        }
        let Some(ToolbarPrompt::SetUpstream {
            local_branch,
            remote,
            remote_dropdown_open: _,
            intent,
            ..
        }) = self.toolbar_prompt.clone()
        else {
            return;
        };
        let target_branch = if self.upstream_branch_input.trim().is_empty() {
            local_branch.clone()
        } else {
            self.upstream_branch_input.trim().to_string()
        };
        if !git::is_valid_branch_name(&target_branch) {
            if let Some(ToolbarPrompt::SetUpstream { error, .. }) = &mut self.toolbar_prompt {
                *error = Some("The given branch name is not valid".into());
            }
            return;
        }
        self.toolbar_prompt = None;
        if self.editing == Some(Field::UpstreamBranch) {
            self.editing = None;
        }
        let refspec = format!("refs/heads/{local_branch}:refs/heads/{target_branch}");
        match intent {
            UpstreamPromptIntent::Push => {
                self.action("Push", &["push", "--set-upstream", "--", &remote, &refspec]);
            }
            UpstreamPromptIntent::ForcePush => {
                self.action(
                    "Force push (with lease)",
                    &[
                        "push",
                        "--force-with-lease",
                        "--force-if-includes",
                        "--set-upstream",
                        "--",
                        &remote,
                        &refspec,
                    ],
                );
            }
            UpstreamPromptIntent::Pull(mode) => {
                let flag = match mode {
                    PullMode::PullFfOnly => "--ff-only",
                    PullMode::PullRebase => "--rebase",
                    _ => "--no-rebase",
                };
                let remote_ref = format!("refs/heads/{target_branch}");
                let mut args = vec!["pull", flag];
                if mode == PullMode::PullFfOnly {
                    args.push("--no-rebase");
                }
                args.extend(["--", &remote, &remote_ref]);
                let args = args.into_iter().map(str::to_string).collect();
                self.start_git_task(
                    mode.action_name(),
                    self.repo.root.clone(),
                    args,
                    true,
                    0,
                    Some(git::PullUpstream { local_branch, remote, remote_branch: target_branch }),
                    None,
                );
            }
            UpstreamPromptIntent::SetUpstreamOnly => {
                self.action(
                    "Set Upstream",
                    &[
                        "branch",
                        &format!("--set-upstream-to=refs/remotes/{remote}/{target_branch}"),
                        "--",
                        &local_branch,
                    ],
                );
            }
        }
    }

    pub(crate) fn push_branch(&mut self, branch: &str, force_with_lease: bool) {
        if !self.real() {
            return;
        }
        if !self.repo.has_head {
            self.notice = "Make a commit before pushing.".into();
            self.error = true;
            return;
        }
        let branch = branch.trim().to_string();
        if branch.is_empty() || branch == "HEAD" || branch == "Detached HEAD" {
            self.notice = "Switch to a local branch before pushing.".into();
            self.error = true;
            return;
        }
        if let Some((remote, remote_branch)) = git::branch_upstream(&self.repo.root, &branch) {
            let refspec = format!("refs/heads/{branch}:refs/heads/{remote_branch}");
            if force_with_lease {
                self.action(
                    "Force push (with lease)",
                    &[
                        "push",
                        "--force-with-lease",
                        "--force-if-includes",
                        "--set-upstream",
                        "--",
                        &remote,
                        &refspec,
                    ],
                );
            } else {
                self.action("Push", &["push", "--set-upstream", "--", &remote, &refspec]);
            }
        } else {
            let intent = if force_with_lease {
                UpstreamPromptIntent::ForcePush
            } else {
                UpstreamPromptIntent::Push
            };
            self.open_set_upstream_prompt(&branch, intent);
        }
    }

    pub(crate) fn push_current_branch(&mut self) {
        if !self.real() {
            return;
        }
        let branch = self.repo.branch.trim().to_string();
        self.push_branch(&branch, false);
    }

    pub(crate) fn push_branch_to_target(
        &mut self,
        branch: &str,
        remote: &str,
        remote_branch: &str,
        force_with_lease: bool,
    ) {
        if !self.real() {
            return;
        }
        if !self.repo.has_head {
            self.notice = "Make a commit before pushing.".into();
            self.error = true;
            return;
        }
        let branch = branch.trim();
        let remote = remote.trim();
        let remote_branch = remote_branch.trim();
        if branch.is_empty() || branch == "HEAD" || branch == "Detached HEAD" {
            self.notice = "Switch to a local branch before pushing.".into();
            self.error = true;
            return;
        }
        if remote.is_empty() || remote_branch.is_empty() {
            self.push_branch(branch, force_with_lease);
            return;
        }
        let refspec = format!("refs/heads/{branch}:refs/heads/{remote_branch}");
        if force_with_lease {
            self.action(
                "Force push (with lease)",
                &[
                    "push",
                    "--force-with-lease",
                    "--force-if-includes",
                    "--set-upstream",
                    "--",
                    remote,
                    &refspec,
                ],
            );
        } else {
            self.action("Push", &["push", "--set-upstream", "--", remote, &refspec]);
        }
    }

    fn pick_open(&mut self) {
        self.pending_pick = Some(PendingPick::OpenRepo);
    }

    /// Replaces `self.repo` on a same-repo refresh, preserving commit selection
    /// and revalidating `selected_stash` by commit ID (clearing it if removed).
    /// Always invalidates `self.graph_cache`.
    fn replace_repo_preserving_selection(&mut self, repo: git::Repo) {
        let remapped = remap_selection_for_refresh(
            &self.repo.commits,
            &repo.commits,
            &repo.stash_ids,
            self.selected,
            self.compare_commit,
            self.selected_stash.as_ref(),
        );
        self.repo = repo;
        self.graph_cache = None;
        self.refresh_branch_filters();
        self.selected = remapped.selected;
        self.compare_commit = remapped.compared;
        self.selected_stash = remapped.selected_stash;
        if remapped.lost_selection || remapped.lost_stash {
            self.working_tree();
        } else if let Some(index) = remapped.selected.filter(|_| remapped.lost_comparison) {
            self.select_commit(index);
        }
    }

    fn select_commit(&mut self, i: usize) {
        self.comparison_data = None;
        self.selected = Some(i);
        self.compare_commit = None;
        self.selected_stash = None;
        self.all_commit_files = None;
        self.show_all_commit_files = false;
        self.file.clear();
        self.file_inspection = None;
        self.file_history_state = None;
        self.blame_lines = None;
        if self.real() {
            let Some(c) = self.repo.commits.get(i) else {
                self.selected = None;
                return;
            };
            let (root, id) = (self.repo.root.clone(), c.id.clone());
            self.diff.clear();
            let counting = self.count_changed_lines({
                let id = id.clone();
                move |root| git::commit_file_numstat(root, &id)
            });
            let (files, statuses) = std::thread::scope(|scope| {
                let files = scope.spawn(|| git::commit_paths(&root, &id, false));
                let statuses = git::commit_file_statuses(&root, &id);
                (files.join(), statuses)
            });
            self.commit_files = files.ok().and_then(Result::ok).unwrap_or_default();
            self.commit_file_statuses = statuses.unwrap_or_default();
            self.show_changed_lines(counting);
        } else {
            self.diff = self
                .repo
                .commits
                .get(i)
                .map(|commit| commit.body.clone())
                .unwrap_or_default();
            self.commit_files = vec![];
            self.commit_file_statuses.clear();
            self.commit_file_stats.clear();
        }
    }
    /// Counts the added and removed lines of each file. That takes seconds for a commit with
    /// tens of thousands of files.
    fn count_changed_lines(
        &mut self,
        count: impl FnOnce(&str) -> Result<LineCounts, String> + Send + 'static,
    ) -> mpsc::Receiver<Result<LineCounts, String>> {
        self.commit_file_stats.clear();
        self.stats_rx = None;
        let root = self.repo.root.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || tx.send(count(&root)));
        rx
    }

    /// Most counts are ready at once. The others are shown later, without holding up the file list.
    fn show_changed_lines(&mut self, counting: mpsc::Receiver<Result<LineCounts, String>>) {
        let wait = Duration::from_millis(if cfg!(test) { 10_000 } else { 60 });
        match counting.recv_timeout(wait) {
            Err(mpsc::RecvTimeoutError::Timeout) => self.stats_rx = Some((self.shown_changes(), counting)),
            counts => self.commit_file_stats = counts.ok().and_then(Result::ok).unwrap_or_default(),
        }
    }

    /// What the list of changed files belongs to: the repository, the commit, and what it is compared with.
    fn shown_changes(&self) -> ShownChanges {
        let id = |index: Option<usize>| Some(self.repo.commits.get(index?)?.id.clone());
        let stash = self.selected_stash.as_ref().map(|(_, commit)| commit.id.clone());
        (self.repo.root.clone(), id(self.selected), id(self.compare_commit), stash)
    }

    /// Shows counts that took longer, unless something else was selected in the meantime.
    pub(crate) fn poll_changed_lines(&mut self) -> bool {
        let Some((owner, rx)) = &self.stats_rx else { return false };
        let counts = match rx.try_recv() {
            _ if *owner != self.shown_changes() => None,
            Err(mpsc::TryRecvError::Empty) => return false,
            counts => counts.ok().and_then(Result::ok),
        };
        self.stats_rx = None;
        if let Some(counts) = counts {
            self.commit_file_stats = counts;
        }
        true
    }

    fn toggle_all_commit_files(&mut self) {
        if self.show_all_commit_files {
            self.show_all_commit_files = false;
            return;
        }
        let Some(commit_id) = self
            .selected
            .filter(|_| self.real())
            .and_then(|index| self.repo.commits.get(index))
            .map(|c| c.id.clone())
        else {
            return;
        };
        if self.all_commit_files.is_none() {
            match git::commit_paths(&self.repo.root, &commit_id, true) {
                Ok(paths) => self.all_commit_files = Some(paths),
                Err(error) => {
                    self.notice = error;
                    self.error = true;
                    return;
                }
            }
        }
        self.show_all_commit_files = true;
    }

    pub(crate) fn toggle_compare_commit(&mut self, i: usize) {
        if !self.real() || i >= self.repo.commits.len() {
            return;
        }
        let Some(first) = self.selected.filter(|&idx| idx < self.repo.commits.len()) else {
            self.select_commit(i);
            return;
        };
        if first == i {
            self.select_commit(i);
            return;
        }
        if self.compare_commit == Some(i) {
            self.select_commit(first);
            return;
        }
        self.comparison_data = None;
        self.compare_commit = Some(i);
        self.selected_stash = None;
        self.all_commit_files = None;
        self.show_all_commit_files = false;
        self.file.clear();
        self.file_inspection = None;
        self.file_history_state = None;
        self.blame_lines = None;
        let (base_idx, head_idx) = if first > i { (first, i) } else { (i, first) };
        let base_id = self.repo.commits[base_idx].id.clone();
        let head_id = self.repo.commits[head_idx].id.clone();
        match git::diff_paths_and_statuses(&self.repo.root, &base_id, &head_id) {
            Ok((paths, statuses)) => {
                self.commit_files = paths;
                self.commit_file_statuses = statuses;
                let ids = (base_id.clone(), head_id.clone());
                let counting = self.count_changed_lines(move |root| git::diff_file_numstat(root, &ids.0, &ids.1));
                self.show_changed_lines(counting);
                self.notice = format!(
                    "Comparing {} ↔ {} ({} changed files)",
                    &base_id[..base_id.len().min(7)],
                    &head_id[..head_id.len().min(7)],
                    self.commit_files.len()
                );
                self.error = false;
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    pub(crate) fn select_stash(&mut self, stash_ref: &str) {
        if !self.real() {
            return;
        }
        self.comparison_data = None;
        self.selected = None;
        self.compare_commit = None;
        self.dialog = None;
        self.all_commit_files = None;
        self.show_all_commit_files = false;
        self.file.clear();
        self.file_inspection = None;
        self.file_history_state = None;
        self.blame_lines = None;
        let Some(stash_id) = self.repo.stash_id(stash_ref) else {
            self.notice = "This stash is unavailable. Refresh the repository and try again.".into();
            self.error = true;
            return;
        };
        match git::stash_commit(&self.repo.root, stash_id) {
            Ok(commit) => {
                let (paths, statuses) =
                    git::stash_paths_and_statuses(&self.repo.root, &commit.id).unwrap_or_default();
                self.commit_files = paths;
                self.commit_file_statuses = statuses;
                let id = commit.id.clone();
                self.selected_stash = Some((stash_ref.to_string(), commit));
                let counting = self.count_changed_lines(move |root| git::stash_file_numstat(root, &id));
                self.show_changed_lines(counting);
                self.diff.clear();
            }
            Err(error) => {
                self.notice = error;
                self.error = true;
            }
        }
    }

    fn active_file_revision(&self) -> Option<&str> {
        if let Some(hist) = &self.file_history_state {
            if let Some(entry) = hist.entries.get(hist.selected_idx) {
                return Some(entry.sha.as_str());
            }
        }
        if let Some((_, commit)) = &self.selected_stash {
            return Some(commit.id.as_str());
        }
        if let Some((_, newer)) = self.compared_commits() {
            return Some(newer);
        }
        self.selected
            .and_then(|index| self.repo.commits.get(index))
            .map(|commit| commit.id.as_str())
    }

    /// The older and the newer commit being compared, whichever was clicked first.
    pub(crate) fn compared_commits(&self) -> Option<(&str, &str)> {
        if self.file_history_state.is_some() {
            return None;
        }
        let (first, second) = (self.selected?, self.compare_commit?);
        let id = |index: usize| self.repo.commits.get(index).map(|commit| commit.id.as_str());
        Some((id(first.max(second))?, id(first.min(second))?))
    }

    /// The selected stash, unless the file's history is open instead.
    pub(crate) fn shown_stash(&self) -> Option<&git::Commit> {
        self.selected_stash.as_ref().filter(|_| self.file_history_state.is_none()).map(|(_, commit)| commit)
    }

    /// The name to restore a version under, and its old name if that was different.
    pub(crate) fn restore_dialog(&mut self, path: &str, revision: String, old_path: Option<String>) {
        self.dialog("Restore file version", path);
        if let Some(dialog) = &mut self.dialog {
            dialog.extra = revision;
            dialog.restore_from = old_path.filter(|old| old != path);
        }
    }

    /// The name the file had in the version shown. History follows renames.
    pub(crate) fn active_file_path(&self) -> &str {
        self.file_history_state
            .as_ref()
            .and_then(|history| history.entries.get(history.selected_idx))
            .map_or(&self.file, |entry| &entry.path)
    }

    pub(crate) fn open_file_history(&mut self) {
        // Choosing it again while it is being read cancels it.
        if self.history_rx.take().is_some() {
            return;
        }
        if self.file_history_state.is_some() {
            self.file_history_state = None;
            self.blame_lines = None;
            self.reload_current_diff();
            if self.file_view {
                self.show_selected_file();
            }
            return;
        }
        if !self.real() || self.file.is_empty() {
            return;
        }
        let rev: String = if let Some((_, stash_commit)) = &self.selected_stash {
            format!("{}^1", stash_commit.id)
        } else if let Some(revision) = self.active_file_revision() {
            revision.to_string()
        } else {
            if !self.repo.has_head {
                self.notice = "No commit history yet in this repository.".into();
                self.error = false;
                return;
            }
            "HEAD".into()
        };
        let (root, file) = (self.repo.root.clone(), self.file.clone());
        match soon(move || git::file_history_entries(&root, &rev, &file)) {
            Ok(entries) => self.show_file_history(entries),
            Err(rx) => {
                let (owner, file) = (self.shown_changes(), self.file.clone());
                self.history_rx = Some(PendingHistory { owner, file, jump: None, rx });
            }
        }
    }

    /// Shows a history that took longer, unless something else was opened in the meantime.
    pub(crate) fn poll_file_history(&mut self) -> bool {
        let Some(pending) = &self.history_rx else { return false };
        let moved_on = pending.file != self.file
            || pending.owner != self.shown_changes()
            || self.file_history_state.is_some()
            || self.file_editor.is_some()
            || self.merge.is_some();
        let entries = match pending.rx.try_recv() {
            _ if moved_on => {
                self.history_rx = None;
                return true;
            }
            Err(mpsc::TryRecvError::Empty) => return false,
            Ok(entries) => entries,
            Err(mpsc::TryRecvError::Disconnected) => Err("Reading the history stopped unexpectedly.".into()),
        };
        let jump = self.history_rx.take().and_then(|pending| pending.jump);
        self.show_file_history(entries);
        if let Some(sha) = jump {
            self.show_blame_commit(&sha);
        }
        true
    }

    fn show_file_history(&mut self, entries: Result<Vec<git::FileHistoryEntry>, String>) {
        match entries {
            Ok(entries) if !entries.is_empty() => {
                self.file_inspection = None;
                self.file_history_state = Some(FileHistoryState {
                    entries,
                    selected_idx: 0,
                });
                self.reload_current_diff();
                if self.blame_lines.is_some() {
                    self.refresh_blame_lines();
                } else if self.file_view {
                    self.show_selected_file();
                }
            }
            Ok(_) => {
                self.notice = "No commit history found for this file".into();
                self.error = false;
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    pub(crate) fn jump_to_blame_commit(&mut self, sha: &str) {
        if !self.real() || self.file.is_empty() || sha.is_empty() {
            return;
        }
        if self.file_history_state.is_none() {
            if self.history_rx.is_none() {
                self.open_file_history();
            }
            if let Some(pending) = &mut self.history_rx {
                pending.jump = Some(sha.to_owned());
                return;
            }
        }
        self.show_blame_commit(sha);
    }

    fn show_blame_commit(&mut self, sha: &str) {
        if let Some(hist) = &mut self.file_history_state {
            if let Some(idx) = hist.entries.iter().position(|e| e.sha == sha) {
                hist.selected_idx = idx;
                self.blame_lines = None;
                self.file_view = false;
                self.reload_current_diff();
                return;
            }
        }
        if let Some(idx) = self.repo.commits.iter().position(|c| c.id == sha) {
            self.select_commit(idx);
        }
    }

    pub(crate) fn select_file_history_commit(&mut self, idx: usize) {
        if let Some(hist) = &mut self.file_history_state {
            if idx < hist.entries.len() {
                hist.selected_idx = idx;
                self.file_inspection = None;
                self.reload_current_diff();
                if self.blame_lines.is_some() {
                    self.refresh_blame_lines();
                } else if self.file_view {
                    self.show_selected_file();
                }
            }
        }
    }

    pub(crate) fn toggle_blame(&mut self) {
        self.diff_search_match = None;
        if self.blame_lines.is_some() {
            self.blame_lines = None;
            return;
        }
        self.file_inspection = None;
        self.refresh_blame_lines();
    }

    fn refresh_blame_lines(&mut self) {
        self.blame_rx = None;
        if !self.real() || self.file.is_empty() {
            return;
        }
        if self.binary_file.is_some() {
            self.blame_lines = Some(Err("Blame is not available for binary files.".into()));
            return;
        }
        let rev = if let Some(r) = self.active_file_revision() {
            if let Some((_, stash_commit)) = &self.selected_stash {
                if r == stash_commit.id
                    && git::show_file_bytes(&self.repo.root, &stash_commit.id, &self.file).is_err()
                {
                    self.blame_lines = Some(Err(
                        "Blame is not available for untracked files in a stash.".into(),
                    ));
                    return;
                }
            }
            r.to_string()
        } else {
            if !self.repo.has_head {
                self.blame_lines = Some(Err(
                    "Blame is not available before the first commit.".into(),
                ));
                return;
            }
            "HEAD".to_string()
        };
        // Git reads the file's whole history, which can take a while.
        let (root, path) = (self.repo.root.clone(), self.active_file_path().to_owned());
        match soon(move || git::file_blame_lines(&root, &rev, &path)) {
            Ok(lines) => self.blame_lines = Some(lines),
            Err(rx) => {
                self.blame_lines = Some(Ok(Vec::new()));
                self.blame_rx = Some(rx);
            }
        }
    }

    /// Shows a blame that took longer, unless it was closed in the meantime.
    pub(crate) fn poll_blame(&mut self) -> bool {
        if self.blame_lines.is_none() {
            self.blame_rx = None;
        }
        let Some(rx) = &self.blame_rx else { return false };
        let lines = match rx.try_recv() {
            Ok(lines) => lines,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("Blame stopped unexpectedly.".into()),
        };
        self.blame_rx = None;
        self.blame_lines = Some(lines);
        true
    }

    fn build_binary_file_info(&self, bytes_hint: Option<&[u8]>) -> git::BinaryFileInfo {
        type ImagePreviewInfo = (Option<std::path::PathBuf>, Option<(u32, u32)>, Option<Vec<u8>>);
        let file = self.active_file_path();
        let full_path = std::path::Path::new(&self.repo.root).join(file);
        let is_image = git::is_image_path(file);
        let load_rev_preview = |rev: &str, tag: &str| -> ImagePreviewInfo {
            let max_read = if is_image { 20 * 1024 * 1024 } else { 0 };
            if max_read == 0 {
                return (None, None, None);
            }
            if let Some(sz) = git::object_size(&self.repo.root, rev, file) {
                if sz == 0 || sz > max_read {
                    return (None, None, None);
                }
            }
            let Ok(bytes) = git::show_file_bytes(&self.repo.root, rev, file) else {
                return (None, None, None);
            };
            let dims = git::image_dimensions(&bytes);
            let p = git::write_preview_temp(&format!("{tag}_{rev}_{}", file), file, &bytes);
            (p, dims, Some(bytes))
        };
        let load_disk_preview = || -> ImagePreviewInfo {
            if !is_image || !full_path.exists() {
                return (None, None, None);
            }
            let Ok(meta) = std::fs::metadata(&full_path) else {
                return (None, None, None);
            };
            if meta.len() == 0 || meta.len() > 20 * 1024 * 1024 {
                return (None, None, None);
            }
            let Ok(bytes) = std::fs::read(&full_path) else {
                return (None, None, None);
            };
            let dims = git::image_dimensions(&bytes);
            // Hash-keyed temp copy avoids stale GPUI image cache when working-tree image changes.
            let p = git::write_preview_temp(&format!("work_{}", file), file, &bytes);
            (p, dims, Some(bytes))
        };

        let mut head_sample: Option<Vec<u8>> = bytes_hint.map(|b| b[..b.len().min(512)].to_vec());
        let (old_size, new_size, old_preview_path, preview_path, old_dims, new_dims) =
            if let Some(commit) = self.shown_stash() {
                let old_rev = format!("{}^1", commit.id);
                let old_s = git::object_size(&self.repo.root, &old_rev, file);
                let new_s = bytes_hint
                    .map(|b| b.len() as u64)
                    .or_else(|| git::object_size(&self.repo.root, &commit.id, file))
                    .or_else(|| {
                        git::object_size(&self.repo.root, &format!("{}^3", commit.id), file)
                    });
                let (old_p, old_d, old_b) = load_rev_preview(&old_rev, "old");
                let (new_p, new_d, new_b) = if is_image {
                    if let Some(b) = bytes_hint {
                        (
                            git::write_preview_temp(&format!("new_stash_{}", file), file, b),
                            git::image_dimensions(b),
                            None,
                        )
                    } else {
                        let first = load_rev_preview(&commit.id, "new");
                        if first.0.is_some() {
                            first
                        } else {
                            load_rev_preview(&format!("{}^3", commit.id), "new")
                        }
                    }
                } else {
                    (None, None, None)
                };
                if head_sample.is_none() {
                    head_sample = new_b.or(old_b);
                }
                (old_s, new_s, old_p, new_p, old_d, new_d)
            } else if let Some(rev) = self.active_file_revision() {
                let old_rev = self
                    .compared_commits()
                    .map_or_else(|| format!("{rev}^"), |(older, _)| older.to_string());
                let old_s = git::object_size(&self.repo.root, &old_rev, file);
                let new_s = bytes_hint
                    .map(|b| b.len() as u64)
                    .or_else(|| git::object_size(&self.repo.root, rev, file));
                let (old_p, old_d, old_b) = load_rev_preview(&old_rev, "old");
                let (new_p, new_d, new_b) = if is_image {
                    if let Some(b) = bytes_hint {
                        (
                            git::write_preview_temp(&format!("new_{rev}_{}", file), file, b),
                            git::image_dimensions(b),
                            None,
                        )
                    } else {
                        load_rev_preview(rev, "new")
                    }
                } else {
                    (None, None, None)
                };
                if head_sample.is_none() {
                    head_sample = new_b.or(old_b);
                }
                (old_s, new_s, old_p, new_p, old_d, new_d)
            } else if self.staged_diff {
                let old_s = git::object_size(&self.repo.root, "HEAD", file);
                let new_s = bytes_hint
                    .map(|b| b.len() as u64)
                    .or_else(|| git::object_size(&self.repo.root, "", file));
                let (old_p, old_d, old_b) = load_rev_preview("HEAD", "old");
                let (new_p, new_d, new_b) = {
                    let staged_res = load_rev_preview("", "staged");
                    if staged_res.0.is_some() {
                        staged_res
                    } else {
                        load_disk_preview()
                    }
                };
                if head_sample.is_none() {
                    head_sample = new_b.or(old_b);
                }
                (old_s, new_s, old_p, new_p, old_d, new_d)
            } else {
                let old_rev = if git::object_size(&self.repo.root, "", file).is_some() {
                    ""
                } else {
                    "HEAD"
                };
                let old_s = git::object_size(&self.repo.root, old_rev, file);
                let new_s = std::fs::metadata(&full_path)
                    .ok()
                    .map(|m| m.len())
                    .or_else(|| bytes_hint.map(|b| b.len() as u64));
                let (old_p, old_d, old_b) = if old_s.is_some() {
                    load_rev_preview(old_rev, "old")
                } else {
                    (None, None, None)
                };
                let (new_p, new_d, new_b) = load_disk_preview();
                if head_sample.is_none() {
                    head_sample = new_b
                        .or_else(|| git::read_file_head(&full_path, 512).ok())
                        .or(old_b);
                }
                (old_s, new_s, old_p, new_p, old_d, new_d)
            };
        let kind = git::detect_binary_kind(file, head_sample.as_deref().unwrap_or(&[]));
        git::BinaryFileInfo {
            path: file.to_string(),
            kind,
            old_size,
            new_size,
            old_dims,
            new_dims,
            is_image,
            old_preview_path,
            preview_path,
        }
    }

    pub(crate) fn stage_file_or_empty_dir(&mut self, path: &str) {
        if !self.real() || self.busy() {
            return;
        }
        if path.ends_with('/') || git::is_empty_dir_path(&self.repo.root, path) {
            let dir_path = if path.ends_with('/') {
                path.to_string()
            } else {
                format!("{path}/")
            };
            match git::ensure_gitkeep_in_empty_dir(&self.repo.root, &dir_path) {
                Ok(keep_rel) => {
                    if self.file == path || self.file == dir_path {
                        self.file = keep_rel.clone();
                    }
                    self.show_toast(
                        ToastVariant::Info,
                        "Added .gitkeep to Empty Directory",
                        format!("Created {keep_rel} so Git can track this folder"),
                        4_000,
                    );
                    self.action("Stage file", &["add", "--", &keep_rel]);
                }
                Err(err) => {
                    self.notice = err;
                    self.error = true;
                }
            }
        } else {
            self.action("Stage file", &["add", "--", path]);
        }
    }

    pub(crate) fn stage_all_changes_with_empty_dirs(&mut self) {
        if !self.real() || self.busy() {
            return;
        }
        if self.repo.has_conflicts() {
            self.notice = "Resolve the conflicted files before staging all changes.".into();
            self.error = true;
            return;
        }
        let empty_dirs: Vec<String> = self
            .repo
            .files
            .iter()
            .filter(|f| f.path.ends_with('/') && git::is_empty_dir_path(&self.repo.root, &f.path))
            .map(|f| f.path.clone())
            .collect();
        for dir in &empty_dirs {
            if let Ok(keep_rel) = git::ensure_gitkeep_in_empty_dir(&self.repo.root, dir) {
                if self.file == *dir {
                    self.file = keep_rel;
                }
            }
        }
        self.action("Stage all", &["add", "--all"]);
    }

    pub(crate) fn create_gitkeep_in_dir(&mut self, path: &str, stage: bool) {
        if !self.real() || self.busy() {
            return;
        }
        match git::ensure_gitkeep_in_empty_dir(&self.repo.root, path) {
            Ok(keep_rel) => {
                self.file = keep_rel.clone();
                if stage {
                    self.staged_diff = true;
                    self.show_toast(
                        ToastVariant::Success,
                        "Staged Empty Directory",
                        format!("Created and staged {keep_rel}"),
                        4_000,
                    );
                    self.action("Stage file", &["add", "--", &keep_rel]);
                } else {
                    self.staged_diff = false;
                    self.show_toast(
                        ToastVariant::Info,
                        "Created .gitkeep",
                        format!("Added {keep_rel} in working directory"),
                        3_500,
                    );
                    self.action("Refresh", &[]);
                }
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
    }

    fn show_selected_file(&mut self) {
        self.diff_search_match = None;
        self.file_view = true;
        self.file_inspection = None;
        self.blame_lines = None;
        let full_path =
            std::path::Path::new(&self.repo.root).join(self.file.trim_end_matches('/'));
        if self.file.ends_with('/') || full_path.is_dir() {
            self.binary_file = None;
            self.file_contents = None;
            return;
        }
        let is_working_tree = self.selected_stash.is_none()
            && self.active_file_revision().is_none()
            && !self.staged_diff;
        if is_working_tree {
            match git::read_file_head(&full_path, 8192) {
                Ok(head) if git::is_binary_bytes(&head) => {
                    self.binary_file = Some(self.build_binary_file_info(Some(&head)));
                    self.file_contents = None;
                    return;
                }
                Ok(_) => {
                    let meta_len = std::fs::metadata(&full_path).ok().map(|m| m.len()).unwrap_or(0);
                    if meta_len > 5 * 1024 * 1024 {
                        self.binary_file = None;
                        self.file_contents = Some(Err(format!(
                            "File is too large to display ({}). Open it in an external editor.",
                            git::format_byte_size(meta_len)
                        )));
                        return;
                    }
                }
                Err(_) if self.binary_file.is_some() => {
                    // Deleted binary file — keep showing the binary info card instead of raw OS error.
                    self.file_contents = None;
                    return;
                }
                Err(err) => {
                    self.binary_file = None;
                    self.file_contents = Some(Err(err));
                    return;
                }
            }
        }
        let raw_bytes = if let Some(commit) = self.shown_stash() {
            git::show_file_bytes(&self.repo.root, &commit.id, &self.file)
                .or_else(|_| git::show_file_bytes(&self.repo.root, &format!("{}^3", commit.id), &self.file))
        } else if let Some(rev) = self.active_file_revision() {
            git::show_file_bytes(&self.repo.root, rev, self.active_file_path())
        } else if self.staged_diff {
            git::show_file_bytes(&self.repo.root, "", &self.file)
        } else {
            std::fs::read(&full_path).map_err(|error| error.to_string())
        };
        match raw_bytes {
            Ok(bytes) if git::is_binary_bytes(&bytes) => {
                self.binary_file = Some(self.build_binary_file_info(Some(&bytes)));
                self.file_contents = None;
            }
            Ok(bytes) => {
                self.binary_file = None;
                self.file_contents = Some(Ok(String::from_utf8_lossy(&bytes).into_owned()));
            }
            Err(_) if self.binary_file.is_some() => {
                self.file_contents = None;
            }
            Err(err) => {
                self.binary_file = None;
                self.file_contents = Some(Err(err));
            }
        }
    }

    /// Shows a tracked file as it is on disk, at a line counted from 1. Line 0 is no line.
    pub(crate) fn open_file_at(&mut self, path: &str, line: usize) {
        self.settings = false;
        self.working_tree();
        self.select_file(path.into(), false);
        self.show_selected_file();
        self.open_at_line.set(line.checked_sub(1));
        self.file_view_scroll.scroll_to_item(line.saturating_sub(1), gpui::ScrollStrategy::Center);
    }

    fn select_file(&mut self, path: String, staged: bool) {
        self.comparison_hunk = None;
        self.comparison_data = None;
        self.diff_scroll = ScrollHandle::new();
        self.diff_hscroll = 0.0;
        self.diff_search_match = None;
        self.pending_diff_scroll = None;
        self.file_view = false;
        self.whitespace_diff = None;
        self.file_contents = None;
        self.binary_file = None;
        self.file_inspection = None;
        self.file_history_state = None;
        self.blame_lines = None;
        self.staged_diff = staged;
        self.file = path.clone();
        self.reload_current_diff();
    }
    pub(crate) fn reload_current_diff(&mut self) {
        if !self.real() || self.file.is_empty() {
            return;
        }
        let is_submodule = self.repo.submodules.iter().any(|s| s == &self.file);
        let dir_check =
            std::path::Path::new(&self.repo.root).join(self.file.trim_end_matches('/'));
        if self.file.ends_with('/') || (!is_submodule && dir_check.is_dir()) {
            self.binary_file = None;
            self.comparison_data = None;
            self.comparison_hunk = None;
            self.diff.clear();
            self.whitespace_diff = None;
            return;
        }
        let had_data = self.comparison_data.is_some();
        let prev_scroll = had_data.then(|| self.comparison_list.logical_scroll_top());
        let is_untracked = self
            .repo
            .files
            .iter()
            .any(|f| f.path == self.file && f.index == '?');
        let mut diff = self.load_file_diff(false);
        if self.active_file_revision().is_none()
            && !self.staged_diff
            && is_untracked
            && diff.as_ref().is_ok_and(String::is_empty)
        {
            let full_path = std::path::Path::new(&self.repo.root).join(&self.file);
            match git::read_file_head(&full_path, 8192) {
                Ok(head) if git::is_binary_bytes(&head) => {
                    self.comparison_data = None;
                    self.comparison_hunk = None;
                    self.binary_file = Some(self.build_binary_file_info(Some(&head)));
                    self.diff.clear();
                    self.whitespace_diff = None;
                    return;
                }
                Ok(_) => {
                    diff = self.load_untracked_file_diff();
                }
                Err(error) => {
                    diff = Err(error);
                }
            }
        }
        if let Ok(ref text) = diff {
            if git::is_binary_diff(text) {
                self.comparison_data = None;
                self.comparison_hunk = None;
                self.binary_file = Some(self.build_binary_file_info(None));
                self.diff.clear();
                self.whitespace_diff = None;
                return;
            }
        }
        let unchanged = self.active_file_revision().is_some()
            && diff.as_ref().is_ok_and(String::is_empty);
        let new_diff = diff.unwrap_or_else(|error| error);
        if had_data
            && self.binary_file.is_none()
            && !unchanged
            && new_diff == self.diff
            && self.whitespace_diff.is_some() == self.session.ignore_whitespace
        {
            return;
        }
        self.binary_file = None;
        self.comparison_data = None;
        self.comparison_hunk = None;
        if prev_scroll.is_some() {
            self.pending_diff_scroll = prev_scroll;
        }
        self.diff = new_diff;
        self.whitespace_diff = self
            .session
            .ignore_whitespace
            .then(|| self.load_whitespace_diff());
        if unchanged {
            self.show_selected_file();
        }
    }
    fn load_untracked_file_diff(&self) -> Result<String, String> {
        let full_path = std::path::Path::new(&self.repo.root).join(&self.file);
        let meta_len = std::fs::metadata(&full_path).ok().map(|m| m.len()).unwrap_or(0);
        if meta_len > 5 * 1024 * 1024 {
            return Err(format!(
                "File is too large to display ({}).",
                git::format_byte_size(meta_len)
            ));
        }
        std::fs::read(&full_path)
            .map(|bytes| {
                let text = String::from_utf8_lossy(&bytes);
                git::format_untracked_file_diff(&self.file, &text)
            })
            .map_err(|error| error.to_string())
    }
    pub(crate) fn load_whitespace_diff(&self) -> Result<String, String> {
        let res = self.load_file_diff(true);
        let is_untracked = self
            .repo
            .files
            .iter()
            .any(|f| f.path == self.file && f.index == '?');
        if self.active_file_revision().is_none()
            && !self.staged_diff
            && is_untracked
            && res.as_ref().is_ok_and(String::is_empty)
            && !self.diff.is_empty()
        {
            return self.load_untracked_file_diff();
        }
        res
    }
    fn current_action_diff(&self) -> Result<String, String> {
        let mut current = self.load_file_diff(false)?;
        let is_untracked = self
            .repo
            .files
            .iter()
            .any(|f| f.path == self.file && f.index == '?');
        if self.active_file_revision().is_none()
            && !self.staged_diff
            && is_untracked
            && current.is_empty()
            && !self.diff.is_empty()
        {
            current = self.load_untracked_file_diff()?;
        }
        if current != self.diff {
            return Err("The diff changed. Reopen the file and try again.".into());
        }
        Ok(current)
    }

    fn load_file_diff(&self, ignore_whitespace: bool) -> Result<String, String> {
        let context_lines = match self.session.diff_layout {
            DiffLayout::Hunks => self.session.preferences.diff_context_lines.max(1),
            DiffLayout::Split | DiffLayout::Inline => 999_999,
        };
        if let Some(commit) = self.shown_stash() {
            return git::stash_file_diff(
                &self.repo.root,
                &commit.id,
                &self.file,
                context_lines,
                ignore_whitespace,
            );
        }
        if let Some((base_id, head_id)) = self.compared_commits() {
            let unified = format!("--unified={context_lines}");
            let mut args = vec![
                "--literal-pathspecs",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                &unified,
            ];
            if ignore_whitespace {
                args.push("--ignore-space-change");
            }
            args.extend(["--end-of-options", base_id, head_id, "--", &self.file]);
            return git::run(&self.repo.root, &args);
        }
        let revision = self.active_file_revision();
        let mut args = vec!["--literal-pathspecs"];
        if revision.is_some() {
            args.extend(["show", "--format=", "--diff-merges=first-parent"]);
        } else {
            args.extend(["diff", "--no-renames"]);
            if self.staged_diff {
                args.push("--cached");
            }
        }
        let unified = format!("--unified={context_lines}");
        args.extend(["--no-ext-diff", "--no-textconv", "--src-prefix=a/", "--dst-prefix=b/", "--no-color", &unified]);
        if ignore_whitespace {
            args.push("--ignore-space-change");
        }
        if let Some(rev) = revision {
            args.extend(["--end-of-options", rev]);
        }
        args.extend(["--", self.active_file_path()]);
        git::run(&self.repo.root, &args)
    }
    pub(crate) fn visible_graph_row_for_commit(&self, commit_idx: usize) -> Option<usize> {
        let query = self.commit_search.trim().to_lowercase();
        let solo_ids = self.solo_branch.as_ref().map(|(_, ids)| ids);
        let mut row = if query.is_empty() {
            1 + if self.hide_stashes_in_graph {
                0
            } else {
                self.repo.stashes.len().min(5)
            }
        } else {
            0
        };
        for (index, c) in self.repo.commits.iter().enumerate() {
            let visible = solo_ids.is_none_or(|ids| ids.contains(&c.id))
                && !self.hidden_branches.values().any(|ids| ids.contains(&c.id))
                && (query.is_empty()
                    || c.subject.to_lowercase().contains(&query)
                    || c.author.to_lowercase().contains(&query)
                    || c.refs.to_lowercase().contains(&query)
                    || c.id.to_lowercase().starts_with(&query));
            if index == commit_idx {
                return visible.then_some(row);
            }
            if visible {
                row += 1;
            }
        }
        None
    }

    pub(crate) fn scroll_history_to_commit(&self, commit_idx: usize) {
        if let Some(row) = self.visible_graph_row_for_commit(commit_idx) {
            self.history_scroll
                .scroll_to_item(row, gpui::ScrollStrategy::Center);
        }
    }

}

// Drawing happens on one thread. Like the fonts, these are per thread so parallel tests do not mix.
thread_local! {
    static RENDER_ZOOM: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    static RENDER_REVIEW_FONT: std::cell::Cell<f32> = const { std::cell::Cell::new(13.0) };
}

pub(crate) fn set_render_zoom(scale: f32) {
    RENDER_ZOOM.set(scale.clamp(0.5, 2.0));
}

pub(crate) fn set_render_review_font(size: f32) {
    RENDER_REVIEW_FONT.set(size.clamp(9.5, 20.0));
}

pub(crate) fn current_render_review_font() -> f32 {
    RENDER_REVIEW_FONT.get()
}

pub(crate) fn current_render_zoom() -> f32 {
    RENDER_ZOOM.get()
}

/// A distance that follows the zoom, without the smallest size that text has.
pub(crate) fn tpx_exact(size: f32) -> gpui::Pixels {
    px(size * current_render_zoom())
}

/// The size of something that has to hold text. It grows with the zoom, but doesn't shrink,
/// so that it stays easy to click.
pub(crate) fn grow(size: f32) -> f32 {
    size * current_render_zoom().max(1.0)
}

pub(crate) fn room(size: f32) -> gpui::Pixels {
    px(grow(size))
}

pub(crate) fn tpx(size: f32) -> gpui::Pixels {
    px((size * current_render_zoom()).max(7.0))
}

#[derive(Clone, Debug)]
pub(crate) struct FileEditState {
    pub(crate) repo_root: String,
    pub(crate) path: String,
    pub(crate) disk_original: String,
    pub(crate) original: String,
    pub(crate) text: String,
    pub(crate) eol: &'static str,
    pub(crate) dirty: bool,
    pub(crate) undo_stack: Vec<(String, usize)>,
    pub(crate) redo_stack: Vec<(String, usize)>,
    pub(crate) preferred_col: Option<usize>,
    pub(crate) highlights: Vec<(std::ops::Range<usize>, u32)>,
    pub(crate) find_open: bool,
    pub(crate) replace_open: bool,
    pub(crate) find_query: String,
    pub(crate) replace_query: String,
    pub(crate) find_case_sensitive: bool,
    pub(crate) find_matches: Vec<std::ops::Range<usize>>,
    pub(crate) find_current: Option<usize>,
}

impl FileEditState {
    pub(crate) fn refresh_highlights(&mut self) {
        self.highlights = syntax::highlight_document(&self.text, &self.path);
    }

    pub(crate) fn push_undo(&mut self, cursor: usize) {
        if self
            .undo_stack
            .last()
            .is_some_and(|(t, _)| t == &self.text)
        {
            return;
        }
        self.undo_stack.push((self.text.clone(), cursor));
        self.limit_undo();
        self.redo_stack.clear();
    }

    /// Each step holds the whole text, so a large file keeps fewer of them.
    pub(crate) fn limit_undo(&mut self) {
        const MAX_BYTES: usize = 64 << 20;
        let mut bytes = 0;
        let fit = self.undo_stack.iter().rev().take(200).take_while(|(text, _)| {
            bytes += text.len();
            bytes <= MAX_BYTES
        });
        let kept = fit.count().max(self.undo_stack.len().min(10));
        self.undo_stack.drain(..self.undo_stack.len() - kept);
    }

    pub(crate) fn recompute_matches(&mut self, near_cursor: usize) {
        self.find_matches.clear();
        if self.find_query.is_empty() {
            self.find_current = None;
            return;
        }
        if self.find_case_sensitive {
            let mut start = 0usize;
            while let Some(rel) = self.text[start..].find(&self.find_query) {
                let s = start + rel;
                let e = s + self.find_query.len();
                self.find_matches.push(s..e);
                start = e.max(s + 1);
                if start >= self.text.len() {
                    break;
                }
            }
        } else {
            let needle: Vec<char> = self.find_query.chars().flat_map(char::to_lowercase).collect();
            if needle.is_empty() {
                self.find_current = None;
                return;
            }
            // Map each lowercased char back to its original byte range in self.text
            let mut hay_chars: Vec<(char, usize, usize)> = Vec::with_capacity(self.text.len());
            for (byte_idx, ch) in self.text.char_indices() {
                let byte_end = byte_idx + ch.len_utf8();
                for lc in ch.to_lowercase() {
                    hay_chars.push((lc, byte_idx, byte_end));
                }
            }
            let nlen = needle.len();
            let mut i = 0usize;
            while i + nlen <= hay_chars.len() {
                let mut matched = true;
                for j in 0..nlen {
                    if hay_chars[i + j].0 != needle[j] {
                        matched = false;
                        break;
                    }
                }
                if matched {
                    let s = hay_chars[i].1;
                    let e = hay_chars[i + nlen - 1].2;
                    if self.find_matches.last().is_none_or(|prev| s >= prev.end) {
                        self.find_matches.push(s..e);
                    }
                    i += nlen;
                } else {
                    i += 1;
                }
            }
        }
        if self.find_matches.is_empty() {
            self.find_current = None;
        } else {
            let idx = self
                .find_matches
                .iter()
                .position(|r| r.start >= near_cursor)
                .unwrap_or(0);
            self.find_current = Some(idx);
        }
    }
}

/// What the panel at the bottom shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BottomTab {
    Terminal,
    GitConsole,
    AiLog,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Filter,
    Summary,
    Description,
    Value,
    Extra,
    Name,
    Email,
    Merge,
    FileEditor,
    EditorFind,
    EditorReplace,
    BranchSearch,
    CommitSearch,
    DiffSearch,
    RepoSearch,
    CloneRepoSearch,
    WorktreeSearch,
    LaunchpadSearch,
    ConsoleSearch,
    AiLogSearch,
    FontSearch,
    Terminal,
    DefaultBranch,
    InitialCommits,
    TerminalShell,
    SshKeyName,
    SigningKey,
    PaletteQuery,
    GitFlowName,
    ConfigKey,
    ConfigVal,
    GrepQuery,
    FileFilter,
    StashMessage,
    UpstreamBranch,
    AiEndpoint,
    AiModel,
    AiApiKey,
    AiAgentCmd,
    AiAgentArgs,
    AiModelFilter,
    AiTimeout,
    AiMaxTokens,
    AiMaxPromptChars,
    AiGlobalInstructions,
    AiCommitInstructions,
    AiExplainInstructions,
    AiMergeGuidance,
    AiQuestion,
    AiFollowUp,
    GitLabServerUrl,
    GitLabToken,
    GitHubServerUrl,
    GitHubToken,
    RebaseReword(usize),
}

#[cfg(target_os = "macos")]
fn set_macos_app_icon() {
    use std::ffi::{c_char, c_void};
    #[link(name = "objc")]
    #[link(name = "AppKit", kind = "framework")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");
    unsafe {
        let msg0: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let msg1: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let msg2_bytes: extern "C" fn(*mut c_void, *mut c_void, *const c_void, usize) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let msg_void0: extern "C" fn(*mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const c_void);
        let msg_void1: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const c_void);

        let ns_data_cls = objc_getClass(c"NSData".as_ptr());
        let sel_data = sel_registerName(c"dataWithBytes:length:".as_ptr());
        let data = msg2_bytes(ns_data_cls, sel_data, ICON_PNG.as_ptr().cast(), ICON_PNG.len());
        if data.is_null() {
            return;
        }

        let ns_image_cls = objc_getClass(c"NSImage".as_ptr());
        let alloc_img = msg0(ns_image_cls, sel_registerName(c"alloc".as_ptr()));
        let image = msg1(alloc_img, sel_registerName(c"initWithData:".as_ptr()), data);
        if image.is_null() {
            return;
        }

        // Apply icon to the running NSApplication and flush the Dock tile / Cmd-Tab switcher.
        let ns_app_cls = objc_getClass(c"NSApplication".as_ptr());
        let ns_app = msg0(ns_app_cls, sel_registerName(c"sharedApplication".as_ptr()));
        if !ns_app.is_null() {
            msg_void1(
                ns_app,
                sel_registerName(c"setApplicationIconImage:".as_ptr()),
                image,
            );
            let dock_tile = msg0(ns_app, sel_registerName(c"dockTile".as_ptr()));
            if !dock_tile.is_null() {
                msg_void0(dock_tile, sel_registerName(c"display".as_ptr()));
            }
        }
    }
}

fn open_workspace_window(
    cx: &mut gpui::App,
    session: Session,
    bounds: WindowBounds,
    detached: bool,
    shot: Option<String>,
    shot_diff: Option<(String, String)>,
    sample_doc_tab: bool,
) -> gpui::Result<gpui::WindowHandle<App>> {
    let screenshot = shot.is_some();
    cx.open_window(
        WindowOptions {
            window_bounds: Some(bounds),
            titlebar: Some(platform::window_titlebar_options("GitScylla")),
            window_min_size: Some(size(px(1000.), px(650.))),
            focus: !screenshot,
            ..Default::default()
        },
        |window, cx| {
            let entity = cx.new(|cx| {
                let mut app = App::from_session(cx, session, shot, shot_diff, detached);
                if screenshot && sample_doc_tab {
                    app.sample_mr_pending = true;
                    app.show_sample_mr_tab();
                }
                // Screenshot-only preview of Launchpad with sample GitLab MRs & issues.
                if screenshot && std::env::args().any(|arg| arg == "--screenshot-launchpad") {
                    let sample = gitlab::sample_launchpad_data();
                    if let Some(first_mr) = sample.merge_requests.first().cloned() {
                        let key = first_mr.launchpad_key();
                        app.launchpad_mr_discussions
                            .insert(key, gitlab::sample_mr_discussions(first_mr.iid));
                        app.launchpad_selected_mr = Some(first_mr);
                    }
                    app.launchpad_data = Some(sample);
                    app.launchpad_section = "All";
                    app.launchpad_last_updated = Some("09:48".into());
                    app.tab = "Launchpad".into();
                }
                // Screenshot-only preview of the Clone repository dialog with sample GitLab repos.
                if screenshot && std::env::args().any(|arg| arg == "--screenshot-clone-dialog") {
                    let projects = gitlab::sample_browse_projects();
                    let first = projects.first().cloned();
                    app.dialog("Clone repository", "");
                    app.gitlab_account.has_saved_token = true;
                    app.gitlab_account.browse_loaded = true;
                    app.gitlab_account.browse_projects = Listing::new(projects, false);
                    if let Some(d) = app.dialog.as_mut() {
                        d.clone_source_tab = "GitLab";
                        if let Some(proj) = first {
                            d.value = proj.preferred_clone_url().to_string();
                            d.extra = format!(
                                "/Users/example/Code/{}",
                                clone_repo_folder_name(&d.value)
                            );
                            d.clone_selected_project = Some(proj);
                        }
                    }
                }
                // Screenshot-only preview of the UI popup with font selector expanded.
                if screenshot && std::env::args().any(|arg| arg == "--screenshot-ui-tuner") {
                    app.available_fonts = collect_user_fonts(cx.text_system().all_font_names());
                    app.ui_tuner_open = true;
                    app.font_picker_open = Some(UiFontRole::Code);
                }
                // Screenshot-only preview of the Git Console with sample commands.
                if screenshot && std::env::args().any(|arg| arg == "--screenshot-git-console") {
                    git::record_sample_console();
                    app.open_git_console();
                    app.console_errors_only =
                        std::env::args().any(|arg| arg == "--screenshot-console-errors");
                }
                // Screenshot-only preview of the full-window 3-Way Merge Editor.
                if screenshot && std::env::args().any(|arg| arg == "--screenshot-merge") {
                    app.merge = Some(git::ConflictEdit::sample_for_preview());
                    app.merge_show_base = true;
                }
                app.focus.focus(window);
                if !screenshot {
                    cx.observe_window_bounds(window, |app, window, _| {
                        app.capture_window_bounds(window);
                    })
                    .detach();
                }
                app.run_updates(window, cx);
                app
            });
            if !screenshot {
                let close_entity = entity.clone();
                window.on_window_should_close(cx, move |window, cx| {
                    let last_workspace = cx
                        .windows()
                        .iter()
                        .filter(|handle| handle.downcast::<App>().is_some())
                        .count() == 1;
                    close_entity.update(cx, |app, cx| {
                        // Git goes on in the background unless this closes the app.
                        let stay = if last_workspace { app.guard_quit() } else { app.guard_draft() };
                        if stay { cx.notify(); return false; }
                        app.save_closing_workspace(window, last_workspace);
                        true
                    })
                });
            }
            entity
        },
    )
}

fn save_open_workspace_windows(cx: &mut gpui::App) {
    let mut primary = None;
    let mut additional = Vec::new();
    for handle in cx
        .windows()
        .into_iter()
        .filter_map(|window| window.downcast::<App>())
    {
        let _ = handle.update(cx, |app, window, _| {
            app.save_draft();
            app.capture_window_bounds(window);
            if app.detached_window {
                additional.push(app.session.workspace_window());
            } else {
                primary = Some(app.session.clone());
            }
        });
    }
    let mut session = match primary {
        Some(session) => session,
        None if additional.is_empty() => return,
        None => {
            let mut session = Session::load();
            additional.remove(0).apply(&mut session);
            session
        }
    };
    session.additional_windows = additional;
    let _ = session.write(); // The app is quitting, so nothing can be shown.
}

fn main() {
    ensure_macos_gui_path();
    let args: Vec<_> = std::env::args().collect();
    let shot = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|index| args.get(index + 1))
        .cloned();
    let shot_diff = shot.as_ref().and_then(|_| {
        let index = args.iter().position(|arg| arg == "--screenshot-diff")?;
        Some((args.get(index + 1)?.clone(), args.get(index + 2)?.clone()))
    });
    // Screenshot-only preview of the merge request tab with sample data.
    let sample_doc_tab = args.iter().any(|arg| arg == "--screenshot-sample-mr");
    Application::new()
        .with_assets(icons::IconAssets)
        .run(move |cx| {
        let screenshot = shot.is_some();
        let mut session = Session::load();
        let additional = std::mem::take(&mut session.additional_windows);
        let initial_bounds = session
            .window_bounds
            .filter(|_| !screenshot)
            .map(|saved| saved.to_window_bounds(cx))
            .unwrap_or_else(|| {
                WindowBounds::Windowed(Bounds::centered(None, size(px(1470.), px(923.)), cx))
            });
        open_workspace_window(
            cx,
            session.clone(),
            initial_bounds,
            false,
            shot,
            shot_diff,
            sample_doc_tab,
        )
        .expect("open GitScylla window");
        if !screenshot {
            if session.preferences.remember_tabs {
                for saved in additional {
                    let mut workspace = session.clone();
                    saved.apply(&mut workspace);
                    let bounds = workspace
                        .window_bounds
                        .map(|saved| saved.to_window_bounds(cx))
                        .unwrap_or_else(|| {
                            WindowBounds::Windowed(Bounds::centered(None, size(px(1100.), px(720.)), cx))
                        });
                    if let Err(error) =
                        open_workspace_window(cx, workspace, bounds, true, None, None, false)
                    {
                        eprintln!("Could not restore workspace window: {error}");
                    }
                }
            }
            cx.on_app_quit(|cx| {
                save_open_workspace_windows(cx);
                async {}
            })
            .detach();
        }
        cx.on_window_closed(|cx| {
            if !cx.windows().iter().any(|window| window.downcast::<App>().is_some()) {
                cx.quit();
            }
        })
        .detach();
        if !screenshot {
            menu::install(cx);
            cx.activate(true);
            #[cfg(target_os = "macos")]
            {
                set_macos_app_icon();
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(250))
                        .await;
                    set_macos_app_icon();
                })
                .detach();
            }
        }
    });
}

#[cfg(test)]
mod app_tests {
    use super::*;

    #[test]
    fn successful_undo_advances_history_even_when_reload_fails() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        git::run(root, &["init", "-b", "main"]).unwrap();
        let commit = |message| {
            git::run(root, &[
                "-c", "user.name=Test", "-c", "user.email=test@example.com",
                "commit", "--allow-empty", "-m", message,
            ]).unwrap();
            git::head_sha(root).unwrap()
        };
        let prev_head = commit("before");
        let after_head = commit("after");
        let mut undo = vec![UndoEntry {
            label: "Commit".into(),
            prev_head: prev_head.clone(),
            prev_branch: "main".into(),
            after_head,
            after_branch: "main".into(),
            saved: None,
        }];
        let mut redo = vec![];

        let result = git::run(root, &["reset", "--mixed", &prev_head])
            .map(|output| (output, Err("refresh failed".into())));
        assert!(matches!(
            apply_history_result(result, -1, &mut undo, &mut redo),
            Err(error) if error == "refresh failed"
        ));

        assert!(undo.is_empty());
        let entry = redo.last().unwrap();
        git::guard_undo_redo(root, &entry.prev_head, &entry.prev_branch).unwrap();
        git::run(root, &["reset", "--mixed", &entry.after_head]).unwrap();
    }

    #[test]
    fn pull_mode_defaults_and_args() {
        assert_eq!(PullMode::default(), PullMode::PullMerge);
        assert_eq!(PullMode::FetchAll.args(true), vec!["fetch", "--all", "--prune"]);
        assert_eq!(PullMode::FetchAll.args(false), vec!["fetch", "--all", "--no-prune"]);
        assert_eq!(PullMode::PullMerge.args(true), vec!["pull", "--no-rebase"]);
        assert_eq!(PullMode::PullFfOnly.args(true), vec!["pull", "--ff-only", "--no-rebase"]);
        assert_eq!(PullMode::PullRebase.args(true), vec!["pull", "--rebase"]);
    }

    #[test]
    fn normalizes_graph_column_order_preserving_custom_positions() {
        let custom = vec![GraphColumn::Sha, GraphColumn::Message, GraphColumn::Sha];
        let norm = normalized_graph_columns(&custom);
        assert_eq!(norm.len(), 7);
        assert_eq!(norm[0], GraphColumn::Sha);
        assert_eq!(norm[1], GraphColumn::Message);
        assert!(norm.contains(&GraphColumn::Ref));
        assert!(norm.contains(&GraphColumn::Graph));
        assert!(norm.contains(&GraphColumn::Pipeline));
        assert!(norm.contains(&GraphColumn::Author));
        assert!(norm.contains(&GraphColumn::Date));
    }

    #[test]
    fn legacy_session_deserializes_with_defaults() {
        let legacy = r#"{"paths":["/tmp/a"],"active":"/tmp/a","diff_layout":"split","ignore_whitespace":false}"#;
        let session: Session = serde_json::from_str(legacy).unwrap();
        assert!(session.additional_windows.is_empty());
        assert_eq!(session.pull_mode, PullMode::PullMerge);
        assert!(session.preferences.auto_prune);
        assert_eq!(session.preferences.default_branch_name, "main");
        assert_eq!(session.preferences.initial_commits, 2000);
        assert!(session.preferences.remember_tabs);
        assert!(session.preferences.show_wip_summary);
        assert!(session.preferences.show_commit_descriptions);
        let preferences: Preferences = serde_json::from_str("{}").unwrap();
        assert!(preferences.show_commit_descriptions);
    }

    #[test]
    fn roundtrips_separate_workspace_windows() {
        let mut primary = Session {
            active: "/tmp/main".into(),
            open_tabs: vec!["/tmp/main".into()],
            ..Session::default()
        };
        for (path, x) in [("/tmp/second", 40.), ("/tmp/third", 80.)] {
            let mut detached = Session {
                active: path.into(),
                open_tabs: vec![path.into()],
                ..Session::default()
            };
            detached.window_bounds = SavedWindowBounds::from_window_bounds(
                WindowBounds::Windowed(Bounds::new(
                    point(px(x), px(50.)),
                    size(px(1100.), px(720.)),
                )),
            );
            primary.additional_windows.push(detached.workspace_window());
        }

        let mut restored: Session =
            serde_json::from_slice(&serde_json::to_vec(&primary).unwrap()).unwrap();
        let additional = std::mem::take(&mut restored.additional_windows);
        assert_eq!(restored.active, "/tmp/main");
        assert_eq!(additional.len(), 2);
        for (saved, (path, x)) in additional.into_iter().zip([("/tmp/second", 40.), ("/tmp/third", 80.)]) {
            let mut workspace = restored.clone();
            saved.apply(&mut workspace);
            assert_eq!(workspace.active, path);
            assert_eq!(workspace.open_tabs, [path]);
            assert_eq!(workspace.window_bounds.unwrap().x, x);
        }
    }

    #[test]
    fn shell_command_runs_in_directory() {
        let out = git::run_shell("/tmp", "/bin/sh", "echo quiet-git-ok").unwrap();
        assert_eq!(out.trim(), "quiet-git-ok");
    }

    #[test]
    fn gitignore_appends_without_duplicates() {
        let dir = std::env::temp_dir().join(format!("quiet-ignore-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap();
        git::run(root, &["init"]).unwrap();
        git::append_gitignore(root, "*.log").unwrap();
        git::append_gitignore(root, "*.log").unwrap();
        git::append_gitignore(root, ".DS_Store").unwrap();
        let content = std::fs::read_to_string(dir.join(".gitignore")).unwrap();
        assert_eq!(content, "*.log\n.DS_Store\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parses_ahead_behind_tracking_strings() {
        assert_eq!(git::parse_track_counts("ahead 3"), Some((3, 0)));
        assert_eq!(git::parse_track_counts("behind 2"), Some((0, 2)));
        assert_eq!(git::parse_track_counts("ahead 4, behind 1"), Some((4, 1)));
        assert_eq!(git::parse_track_counts(""), None);
    }

    #[test]
    fn reads_commit_template_skipping_comments() {
        let dir = std::env::temp_dir().join(format!("quiet-tpl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_str().unwrap();
        git::run(root, &["init"]).unwrap();
        let tpl = dir.join(".gitmessage");
        std::fs::write(&tpl, "# comment\nfeat: subject\n\nBody details\n# another\n").unwrap();
        git::run(root, &["config", "commit.template", tpl.to_str().unwrap()]).unwrap();
        let (summary, body) = git::read_commit_template(root).unwrap();
        assert_eq!(summary, "feat: subject");
        assert_eq!(body, "Body details");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn derives_clone_folder_name_from_url_and_ssh() {
        assert_eq!(clone_repo_folder_name("https://github.com/user/my-repo.git"), "my-repo");
        assert_eq!(clone_repo_folder_name("git@github.com:org/project.git"), "project");
        assert_eq!(clone_repo_folder_name("/tmp/local-repo/"), "local-repo");
        assert_eq!(clone_repo_folder_name(""), "repository");
    }

    #[test]
    fn saves_and_validates_window_bounds() {
        let wb = WindowBounds::Windowed(Bounds::new(
            point(px(120.), px(80.)),
            size(px(1280.), px(820.)),
        ));
        let saved = SavedWindowBounds::from_window_bounds(wb).unwrap();
        let json = serde_json::to_string(&saved).unwrap();
        let roundtrip: SavedWindowBounds = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtrip, saved);
        let display = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.)));
        assert!(roundtrip.intersects_any_display(&[display]));
        let offscreen = SavedWindowBounds {
            x: 4000.0,
            y: 2000.0,
            width: 1200.0,
            height: 800.0,
            state: SavedWindowState::Windowed,
        };
        assert!(!offscreen.intersects_any_display(&[display]));
        assert!(SavedWindowBounds::from_window_bounds(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(20.), px(20.)),
        )))
        .is_none());
    }

    #[test]
    fn advances_to_next_diff_file_when_staging_current_file() {
        let f = |path: &str, index: char, work: char| git::File {
            path: path.into(),
            index,
            work,
        };
        let prev = vec![f("a.rs", ' ', 'M'), f("b.rs", ' ', 'M'), f("c.rs", ' ', 'M')];
        let after_a = vec![f("a.rs", 'M', ' '), f("b.rs", ' ', 'M'), f("c.rs", ' ', 'M')];
        assert_eq!(
            next_diff_file_in_group(&prev, &after_a, "a.rs", false, "", false).as_deref(),
            Some("b.rs")
        );
        let after_c = vec![f("a.rs", ' ', 'M'), f("b.rs", ' ', 'M'), f("c.rs", 'M', ' ')];
        assert_eq!(
            next_diff_file_in_group(&prev, &after_c, "c.rs", false, "", false).as_deref(),
            Some("b.rs")
        );
        let after_all = vec![f("a.rs", 'M', ' '), f("b.rs", 'M', ' '), f("c.rs", 'M', ' ')];
        assert_eq!(
            next_diff_file_in_group(&prev, &after_all, "a.rs", false, "", false),
            None
        );
    }

    #[test]
    fn file_editor_find_matches_case_sensitivity_unicode_and_undo_cap() {
        let mut ed = FileEditState {
            repo_root: String::new(),
            path: "demo.rs".into(),
            disk_original: String::new(),
            original: "Alpha beta\nALPHA café\nalpha\n".into(),
            text: "Alpha beta\nALPHA café\nalpha\n".into(),
            eol: "\n",
            dirty: false,
            undo_stack: Vec::new(),
            redo_stack: vec![("future".into(), 0)],
            preferred_col: None,
            highlights: Vec::new(),
            find_open: true,
            replace_open: false,
            find_query: "alpha".into(),
            replace_query: String::new(),
            find_case_sensitive: false,
            find_matches: Vec::new(),
            find_current: None,
        };
        ed.recompute_matches(0);
        assert_eq!(ed.find_matches.len(), 3);
        assert_eq!(ed.find_current, Some(0));

        // Nearest match from middle of file selects the second occurrence
        ed.recompute_matches(6);
        assert_eq!(ed.find_current, Some(1));

        // Case-sensitive matches only exact lowercase "alpha"
        ed.find_case_sensitive = true;
        ed.recompute_matches(0);
        assert_eq!(ed.find_matches.len(), 1);
        assert_eq!(&ed.text[ed.find_matches[0].clone()], "alpha");

        // Unicode case-insensitive match
        ed.find_case_sensitive = false;
        ed.find_query = "CAFÉ".into();
        ed.recompute_matches(0);
        assert_eq!(ed.find_matches.len(), 1);
        assert_eq!(&ed.text[ed.find_matches[0].clone()], "café");

        // Empty query clears matches
        ed.find_query.clear();
        ed.recompute_matches(0);
        assert!(ed.find_matches.is_empty());
        assert_eq!(ed.find_current, None);

        // Undo stack clears redo, deduplicates consecutive identical states, and caps at 200
        for i in 0..210usize {
            ed.text = format!("v{i}");
            ed.push_undo(i);
            ed.push_undo(i); // duplicate should not push twice
        }
        assert!(ed.redo_stack.is_empty());
        assert_eq!(ed.undo_stack.len(), 200);
        assert_eq!(ed.undo_stack.last().unwrap().0, "v209");
    }

    #[test]
    fn zoom_and_ui_metrics_clamp_round_and_deserialize_legacy() {
        set_render_zoom(0.1);
        assert!((current_render_zoom() - 0.5).abs() < 0.001);
        assert_eq!(f32::from(tpx(10.0)), 7.0); // 7px floor

        set_render_zoom(3.5);
        assert!((current_render_zoom() - 2.0).abs() < 0.001);
        assert_eq!(f32::from(tpx(12.0)), 24.0);

        set_render_zoom(1.0);
        assert_eq!(f32::from(tpx(12.0)), 12.0);

        set_render_review_font(5.0);
        assert_eq!(current_render_review_font(), 9.5);
        set_render_review_font(40.0);
        assert_eq!(current_render_review_font(), 20.0);
        set_render_review_font(13.0);

        let all_keys = [
            UiMetricKey::UiFont,
            UiMetricKey::CommitSubjectFont,
            UiMetricKey::CommitMetaFont,
            UiMetricKey::DiffFont,
            UiMetricKey::ToolbarFont,
            UiMetricKey::CommitInputFont,
            UiMetricKey::GraphRowH,
            UiMetricKey::GraphNodeSize,
            UiMetricKey::GraphLaneStep,
            UiMetricKey::GraphHeaderH,
            UiMetricKey::TabBarH,
            UiMetricKey::ToolbarH,
            UiMetricKey::StatusBarH,
            UiMetricKey::SidebarRowH,
            UiMetricKey::FileRowH,
            UiMetricKey::SectionHeaderH,
            UiMetricKey::PanelPad,
            UiMetricKey::DiffLineH,
            UiMetricKey::GitLabListFont,
            UiMetricKey::GitLabListMetaFont,
            UiMetricKey::GitLabListMaxH,
            UiMetricKey::PipelineBadgeFont,
            UiMetricKey::GitLabModalFont,
            UiMetricKey::GitLabLogFont,
            UiMetricKey::EditorFont,
            UiMetricKey::EditorGutterPad,
            UiMetricKey::MergeCodeFont,
            UiMetricKey::MergeOutputH,
            UiMetricKey::ReviewFont,
            UiMetricKey::TerminalFont,
        ];
        let mut metrics = UiMetrics::default();
        for key in all_keys {
            let (min, max) = key.range();
            assert!(!key.label().is_empty());
            key.set(&mut metrics, min - 50.0);
            assert_eq!(key.get(&metrics), min);
            key.set(&mut metrics, max + 50.0);
            assert_eq!(key.get(&metrics), max);
            let mid = ((min + max) * 0.5 * 2.0).round() / 2.0;
            key.set(&mut metrics, mid + 0.12);
            assert_eq!(key.get(&metrics), mid);
        }

        let legacy: UiMetrics = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy, UiMetrics::default());
    }

    #[test]
    fn editor_word_and_line_bounds_handle_punctuation_and_multiline() {
        let s = "fn hello_world(x: usize)\nsecond line\n";
        assert_eq!(App::word_bounds_at(s, 5), (3, 14));
        assert_eq!(&s[3..14], "hello_world");
        assert_eq!(App::line_bounds_at(s, 5), (0, 24));
        assert_eq!(App::line_bounds_at(s, 27), (25, 36));
        assert_eq!(&s[25..36], "second line");
    }

    #[test]
    fn branch_ref_and_file_editor_undo_redo_roundtrip() {
        assert_eq!(App::branch_ref("main", false), "refs/heads/main");
        assert_eq!(App::branch_ref("origin/main", true), "refs/remotes/origin/main");
        assert_eq!(App::branch_ref("origin/feat/ui", true), "refs/remotes/origin/feat/ui");

        let mut ed = FileEditState {
            repo_root: String::new(),
            path: "demo.txt".into(),
            disk_original: String::new(),
            original: "hello".into(),
            text: "hello".into(),
            eol: "\n",
            dirty: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            preferred_col: None,
            highlights: Vec::new(),
            find_open: false,
            replace_open: false,
            find_query: String::new(),
            replace_query: String::new(),
            find_case_sensitive: false,
            find_matches: Vec::new(),
            find_current: None,
        };
        assert_eq!(ed.text, ed.original);
        ed.push_undo(5);
        ed.text = "hello world".into();
        assert_ne!(ed.text, ed.original);
        ed.push_undo(11);
        ed.text = "hello world!".into();
        assert_eq!(ed.undo_stack.len(), 2);

        // Pop undo back to "hello world", then back to "hello"
        let (prev, cur) = ed.undo_stack.pop().unwrap();
        ed.redo_stack.push((ed.text.clone(), 12));
        ed.text = prev;
        assert_eq!(ed.text, "hello world");
        assert_eq!(cur, 11);

        let (orig, cur0) = ed.undo_stack.pop().unwrap();
        ed.redo_stack.push((ed.text.clone(), cur));
        ed.text = orig;
        assert_eq!(ed.text, "hello");
        assert_eq!(cur0, 5);
        assert_eq!(ed.text, ed.original);
        assert_eq!(ed.redo_stack.len(), 2);
    }

    fn test_commit(id: &str) -> git::Commit {
        git::Commit {
            id: id.into(),
            parents: Vec::new(),
            refs: String::new(),
            subject: id.into(),
            author: "Test".into(),
            author_email: "test@example.com".into(),
            date: "now".into(),
            date_time: String::new(),
            body: String::new(),
            committer: String::new(),
            committed_date: String::new(),
        }
    }

    #[test]
    fn same_repo_refresh_preserves_commit_and_revalidates_or_clears_stash() {
        let old_commits = vec![test_commit("aaa"), test_commit("bbb")];
        let new_commits = vec![test_commit("ccc"), test_commit("aaa"), test_commit("bbb")];
        let stash_commit = test_commit("stash1");
        let old_stash = ("stash@{0}".to_string(), stash_commit.clone());

        // Stash shifted from stash@{0} to stash@{1} after another stash was pushed.
        let shifted = remap_selection_for_refresh(
            &old_commits,
            &new_commits,
            &["stash2".into(), "stash1".into()],
            Some(0),
            None,
            Some(&old_stash),
        );
        assert_eq!(shifted.selected, Some(1));
        assert!(!shifted.lost_selection);
        assert!(!shifted.lost_stash);
        assert_eq!(
            shifted.selected_stash.as_ref().map(|(sel, c)| (sel.as_str(), c.id.as_str())),
            Some(("stash@{1}", "stash1"))
        );

        // Stash was dropped/popped externally -> cleared and flagged as lost.
        let dropped = remap_selection_for_refresh(
            &old_commits,
            &new_commits,
            &["stash2".into()],
            Some(0),
            None,
            Some(&old_stash),
        );
        assert_eq!(dropped.selected, Some(1));
        assert!(dropped.selected_stash.is_none());
        assert!(dropped.lost_stash);
    }

    #[test]
    fn refresh_diff_action_gates_preservation_on_same_repo_refresh() {
        // Same-repo refresh with open editor preserves and reloads.
        assert_eq!(
            refresh_diff_action("Refresh", true, true, true, false),
            RefreshDiffAction::ReloadCurrent
        );
        // Same-repo refresh with changed file still present reloads; gone file clears (doesn't advance).
        assert_eq!(
            refresh_diff_action("Refresh", true, true, false, true),
            RefreshDiffAction::ReloadCurrent
        );
        assert_eq!(
            refresh_diff_action("Refresh", true, true, false, false),
            RefreshDiffAction::Clear
        );
        // Refresh that resolved to a DIFFERENT repo root must NOT preserve diff or editor state.
        assert_eq!(
            refresh_diff_action("Refresh", false, true, true, true),
            RefreshDiffAction::Clear
        );
        // Staging a file still advances to the next file when the staged file leaves the group.
        assert_eq!(
            refresh_diff_action("Stage file", false, true, false, false),
            RefreshDiffAction::AdvanceNext
        );
    }

    #[test]
    fn repository_management_refresh_plan_handles_no_open_repo() {
        assert_eq!(refresh_plan("Repository Management", false), (true, false));
        assert_eq!(refresh_plan("Repository Management", true), (true, true));
        assert_eq!(refresh_plan("Graph", true), (false, true));
        assert_eq!(refresh_plan("Graph", false), (false, false));
    }
}

mod preview;
