mod ai;
mod git;
mod gitlab;
mod icons;
mod menu;
mod panels;
mod platform;
mod review;
mod syntax;
mod terminal;
mod watch;
mod workspace;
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
fn default_commit_box_h() -> f32 {
    142.0
}
fn default_unstaged_h() -> f32 {
    200.0
}
fn default_staged_h() -> f32 {
    160.0
}

fn default_ui_font() -> f32 { 13.0 }
fn default_commit_subject_font() -> f32 { 12.0 }
fn default_commit_meta_font() -> f32 { 11.0 }
fn default_diff_font() -> f32 { 13.0 }
fn default_toolbar_font() -> f32 { 10.5 }
fn default_commit_input_font() -> f32 { 12.5 }
fn default_graph_row_h() -> f32 { 26.0 }
fn default_graph_node_size() -> f32 { 18.0 }
fn default_graph_lane_step() -> f32 { 16.0 }
fn default_graph_header_h() -> f32 { 25.0 }
fn default_tab_bar_h() -> f32 { 38.0 }
fn default_toolbar_h() -> f32 { 48.0 }
fn default_status_bar_h() -> f32 { 26.0 }
fn default_sidebar_row_h() -> f32 { 26.0 }
fn default_file_row_h() -> f32 { 28.0 }
fn default_section_header_h() -> f32 { 34.0 }
fn default_panel_pad() -> f32 { 12.0 }
fn default_diff_line_h() -> f32 { 19.0 }
fn default_gitlab_list_font() -> f32 { 11.5 }
fn default_gitlab_list_meta_font() -> f32 { 10.0 }
fn default_gitlab_list_max_h() -> f32 { 210.0 }
fn default_pipeline_badge_font() -> f32 { 10.0 }
fn default_gitlab_modal_font() -> f32 { 12.0 }
fn default_gitlab_log_font() -> f32 { 11.0 }
fn default_editor_font() -> f32 { 12.0 }
fn default_editor_gutter_pad() -> f32 { 22.0 }
fn default_merge_code_font() -> f32 { 11.5 }
fn default_merge_output_h() -> f32 { 210.0 }
fn default_review_font() -> f32 { 13.0 }
fn default_terminal_font() -> f32 { 12.0 }

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct UiMetrics {
    #[serde(default = "default_ui_font")]
    pub(crate) ui_font: f32,
    #[serde(default = "default_commit_subject_font")]
    pub(crate) commit_subject_font: f32,
    #[serde(default = "default_commit_meta_font")]
    pub(crate) commit_meta_font: f32,
    #[serde(default = "default_diff_font")]
    pub(crate) diff_font: f32,
    #[serde(default = "default_toolbar_font")]
    pub(crate) toolbar_font: f32,
    #[serde(default = "default_commit_input_font")]
    pub(crate) commit_input_font: f32,
    #[serde(default = "default_graph_row_h")]
    pub(crate) graph_row_h: f32,
    #[serde(default = "default_graph_node_size")]
    pub(crate) graph_node_size: f32,
    #[serde(default = "default_graph_lane_step")]
    pub(crate) graph_lane_step: f32,
    #[serde(default = "default_graph_header_h")]
    pub(crate) graph_header_h: f32,
    #[serde(default = "default_tab_bar_h")]
    pub(crate) tab_bar_h: f32,
    #[serde(default = "default_toolbar_h")]
    pub(crate) toolbar_h: f32,
    #[serde(default = "default_status_bar_h")]
    pub(crate) status_bar_h: f32,
    #[serde(default = "default_sidebar_row_h")]
    pub(crate) sidebar_row_h: f32,
    #[serde(default = "default_file_row_h")]
    pub(crate) file_row_h: f32,
    #[serde(default = "default_section_header_h")]
    pub(crate) section_header_h: f32,
    #[serde(default = "default_panel_pad")]
    pub(crate) panel_pad: f32,
    #[serde(default = "default_diff_line_h")]
    pub(crate) diff_line_h: f32,
    #[serde(default = "default_gitlab_list_font")]
    pub(crate) gitlab_list_font: f32,
    #[serde(default = "default_gitlab_list_meta_font")]
    pub(crate) gitlab_list_meta_font: f32,
    #[serde(default = "default_gitlab_list_max_h")]
    pub(crate) gitlab_list_max_h: f32,
    #[serde(default = "default_pipeline_badge_font")]
    pub(crate) pipeline_badge_font: f32,
    #[serde(default = "default_gitlab_modal_font")]
    pub(crate) gitlab_modal_font: f32,
    #[serde(default = "default_gitlab_log_font")]
    pub(crate) gitlab_log_font: f32,
    #[serde(default = "default_editor_font")]
    pub(crate) editor_font: f32,
    #[serde(default = "default_editor_gutter_pad")]
    pub(crate) editor_gutter_pad: f32,
    #[serde(default = "default_merge_code_font")]
    pub(crate) merge_code_font: f32,
    #[serde(default = "default_merge_output_h")]
    pub(crate) merge_output_h: f32,
    #[serde(default = "default_review_font")]
    pub(crate) review_font: f32,
    #[serde(default = "default_terminal_font")]
    pub(crate) terminal_font: f32,
    #[serde(default)]
    pub(crate) ui_font_family: String,
    #[serde(default)]
    pub(crate) graph_font_family: String,
    #[serde(default)]
    pub(crate) code_font_family: String,
    #[serde(default)]
    pub(crate) terminal_font_family: String,
}

impl Default for UiMetrics {
    fn default() -> Self {
        Self {
            ui_font: default_ui_font(),
            commit_subject_font: default_commit_subject_font(),
            commit_meta_font: default_commit_meta_font(),
            diff_font: default_diff_font(),
            toolbar_font: default_toolbar_font(),
            commit_input_font: default_commit_input_font(),
            graph_row_h: default_graph_row_h(),
            graph_node_size: default_graph_node_size(),
            graph_lane_step: default_graph_lane_step(),
            graph_header_h: default_graph_header_h(),
            tab_bar_h: default_tab_bar_h(),
            toolbar_h: default_toolbar_h(),
            status_bar_h: default_status_bar_h(),
            sidebar_row_h: default_sidebar_row_h(),
            file_row_h: default_file_row_h(),
            section_header_h: default_section_header_h(),
            panel_pad: default_panel_pad(),
            diff_line_h: default_diff_line_h(),
            gitlab_list_font: default_gitlab_list_font(),
            gitlab_list_meta_font: default_gitlab_list_meta_font(),
            gitlab_list_max_h: default_gitlab_list_max_h(),
            pipeline_badge_font: default_pipeline_badge_font(),
            gitlab_modal_font: default_gitlab_modal_font(),
            gitlab_log_font: default_gitlab_log_font(),
            editor_font: default_editor_font(),
            editor_gutter_pad: default_editor_gutter_pad(),
            merge_code_font: default_merge_code_font(),
            merge_output_h: default_merge_output_h(),
            review_font: default_review_font(),
            terminal_font: default_terminal_font(),
            ui_font_family: String::new(),
            graph_font_family: String::new(),
            code_font_family: String::new(),
            terminal_font_family: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UiFontRole {
    Ui,
    Graph,
    Code,
    Terminal,
}

impl UiFontRole {
    pub(crate) const ALL: [Self; 4] = [Self::Ui, Self::Graph, Self::Code, Self::Terminal];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Ui => "UI / Interface",
            Self::Graph => "Commit Graph",
            Self::Code => "Code & Diffs",
            Self::Terminal => "Terminal & Console",
        }
    }

    pub(crate) fn default_label(self) -> &'static str {
        match self {
            Self::Ui => "System Default",
            Self::Graph => "Inherit UI Font",
            Self::Code => "System Monospace",
            Self::Terminal => "Inherit Code Font",
        }
    }

    pub(crate) fn get(self, m: &UiMetrics) -> &str {
        match self {
            Self::Ui => &m.ui_font_family,
            Self::Graph => &m.graph_font_family,
            Self::Code => &m.code_font_family,
            Self::Terminal => &m.terminal_font_family,
        }
    }

    pub(crate) fn set(self, m: &mut UiMetrics, family: String) {
        match self {
            Self::Ui => m.ui_font_family = family,
            Self::Graph => m.graph_font_family = family,
            Self::Code => m.code_font_family = family,
            Self::Terminal => m.terminal_font_family = family,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UiMetricKey {
    UiFont,
    CommitSubjectFont,
    CommitMetaFont,
    DiffFont,
    ToolbarFont,
    CommitInputFont,
    GraphRowH,
    GraphNodeSize,
    GraphLaneStep,
    GraphHeaderH,
    TabBarH,
    ToolbarH,
    StatusBarH,
    SidebarRowH,
    FileRowH,
    SectionHeaderH,
    PanelPad,
    DiffLineH,
    GitLabListFont,
    GitLabListMetaFont,
    GitLabListMaxH,
    PipelineBadgeFont,
    GitLabModalFont,
    GitLabLogFont,
    EditorFont,
    EditorGutterPad,
    MergeCodeFont,
    MergeOutputH,
    ReviewFont,
    TerminalFont,
}

impl UiMetricKey {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::UiFont => "Base UI font",
            Self::CommitSubjectFont => "Commit message font",
            Self::CommitMetaFont => "Graph metadata & pill font",
            Self::DiffFont => "Diff & file code font",
            Self::ToolbarFont => "Toolbar label font",
            Self::CommitInputFont => "Commit box input font",
            Self::GraphRowH => "Commit row height",
            Self::GraphNodeSize => "Graph avatar node size",
            Self::GraphLaneStep => "Graph lane spacing",
            Self::GraphHeaderH => "Graph header height",
            Self::TabBarH => "Tab bar height",
            Self::ToolbarH => "Toolbar height",
            Self::StatusBarH => "Status bar height",
            Self::SidebarRowH => "Sidebar row height",
            Self::FileRowH => "File list row height",
            Self::SectionHeaderH => "Pane header height",
            Self::PanelPad => "Panel horizontal padding",
            Self::DiffLineH => "Diff & file line height",
            Self::GitLabListFont => "MR & Issues title font",
            Self::GitLabListMetaFont => "MR & Issues metadata font",
            Self::GitLabListMaxH => "MR & Issues list max height",
            Self::PipelineBadgeFont => "Pipeline badge font",
            Self::GitLabModalFont => "GitLab popup body font",
            Self::GitLabLogFont => "Pipeline job log font",
            Self::EditorFont => "In-app editor code font",
            Self::EditorGutterPad => "Editor line-number gutter pad",
            Self::MergeCodeFont => "3-way merge code font",
            Self::MergeOutputH => "3-way merge output height",
            Self::ReviewFont => "AI review text font",
            Self::TerminalFont => "Terminal font",
        }
    }

    pub(crate) fn range(self) -> (f32, f32) {
        match self {
            Self::UiFont => (9.0, 18.0),
            Self::CommitSubjectFont => (9.0, 18.0),
            Self::CommitMetaFont => (8.5, 16.0),
            Self::DiffFont => (9.0, 20.0),
            Self::ToolbarFont => (8.0, 16.0),
            Self::CommitInputFont => (9.0, 18.0),
            Self::GraphRowH => (18.0, 44.0),
            Self::GraphNodeSize => (12.0, 28.0),
            Self::GraphLaneStep => (10.0, 30.0),
            Self::GraphHeaderH => (18.0, 42.0),
            Self::TabBarH => (26.0, 52.0),
            Self::ToolbarH => (34.0, 68.0),
            Self::StatusBarH => (18.0, 40.0),
            Self::SidebarRowH => (18.0, 40.0),
            Self::FileRowH => (18.0, 42.0),
            Self::SectionHeaderH => (22.0, 46.0),
            Self::PanelPad => (4.0, 24.0),
            Self::DiffLineH => (13.0, 32.0),
            Self::GitLabListFont => (8.5, 18.0),
            Self::GitLabListMetaFont => (8.0, 15.0),
            Self::GitLabListMaxH => (100.0, 500.0),
            Self::PipelineBadgeFont => (8.0, 16.0),
            Self::GitLabModalFont => (9.0, 18.0),
            Self::GitLabLogFont => (8.5, 18.0),
            Self::EditorFont => (9.0, 22.0),
            Self::EditorGutterPad => (8.0, 48.0),
            Self::MergeCodeFont => (9.0, 20.0),
            Self::MergeOutputH => (120.0, 420.0),
            Self::ReviewFont => (9.5, 20.0),
            Self::TerminalFont => (9.0, 20.0),
        }
    }

    pub(crate) fn default_val(self) -> f32 {
        let d = UiMetrics::default();
        self.get(&d)
    }

    pub(crate) fn get(self, m: &UiMetrics) -> f32 {
        match self {
            Self::UiFont => m.ui_font,
            Self::CommitSubjectFont => m.commit_subject_font,
            Self::CommitMetaFont => m.commit_meta_font,
            Self::DiffFont => m.diff_font,
            Self::ToolbarFont => m.toolbar_font,
            Self::CommitInputFont => m.commit_input_font,
            Self::GraphRowH => m.graph_row_h,
            Self::GraphNodeSize => m.graph_node_size,
            Self::GraphLaneStep => m.graph_lane_step,
            Self::GraphHeaderH => m.graph_header_h,
            Self::TabBarH => m.tab_bar_h,
            Self::ToolbarH => m.toolbar_h,
            Self::StatusBarH => m.status_bar_h,
            Self::SidebarRowH => m.sidebar_row_h,
            Self::FileRowH => m.file_row_h,
            Self::SectionHeaderH => m.section_header_h,
            Self::PanelPad => m.panel_pad,
            Self::DiffLineH => m.diff_line_h,
            Self::GitLabListFont => m.gitlab_list_font,
            Self::GitLabListMetaFont => m.gitlab_list_meta_font,
            Self::GitLabListMaxH => m.gitlab_list_max_h,
            Self::PipelineBadgeFont => m.pipeline_badge_font,
            Self::GitLabModalFont => m.gitlab_modal_font,
            Self::GitLabLogFont => m.gitlab_log_font,
            Self::EditorFont => m.editor_font,
            Self::EditorGutterPad => m.editor_gutter_pad,
            Self::MergeCodeFont => m.merge_code_font,
            Self::MergeOutputH => m.merge_output_h,
            Self::ReviewFont => m.review_font,
            Self::TerminalFont => m.terminal_font,
        }
    }

    pub(crate) fn set(self, m: &mut UiMetrics, val: f32) {
        let (min, max) = self.range();
        let v = (val * 2.0).round() / 2.0;
        let v = v.clamp(min, max);
        match self {
            Self::UiFont => m.ui_font = v,
            Self::CommitSubjectFont => m.commit_subject_font = v,
            Self::CommitMetaFont => m.commit_meta_font = v,
            Self::DiffFont => m.diff_font = v,
            Self::ToolbarFont => m.toolbar_font = v,
            Self::CommitInputFont => m.commit_input_font = v,
            Self::GraphRowH => m.graph_row_h = v,
            Self::GraphNodeSize => m.graph_node_size = v,
            Self::GraphLaneStep => m.graph_lane_step = v,
            Self::GraphHeaderH => m.graph_header_h = v,
            Self::TabBarH => m.tab_bar_h = v,
            Self::ToolbarH => m.toolbar_h = v,
            Self::StatusBarH => m.status_bar_h = v,
            Self::SidebarRowH => m.sidebar_row_h = v,
            Self::FileRowH => m.file_row_h = v,
            Self::SectionHeaderH => m.section_header_h = v,
            Self::PanelPad => m.panel_pad = v,
            Self::DiffLineH => m.diff_line_h = v,
            Self::GitLabListFont => m.gitlab_list_font = v,
            Self::GitLabListMetaFont => m.gitlab_list_meta_font = v,
            Self::GitLabListMaxH => m.gitlab_list_max_h = v,
            Self::PipelineBadgeFont => m.pipeline_badge_font = v,
            Self::GitLabModalFont => m.gitlab_modal_font = v,
            Self::GitLabLogFont => m.gitlab_log_font = v,
            Self::EditorFont => m.editor_font = v,
            Self::EditorGutterPad => m.editor_gutter_pad = v,
            Self::MergeCodeFont => m.merge_code_font = v,
            Self::MergeOutputH => m.merge_output_h = v,
            Self::ReviewFont => m.review_font = v,
            Self::TerminalFont => m.terminal_font = v,
        }
    }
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

#[derive(Clone, Debug)]
pub(crate) struct InteractiveRebaseState {
    root: String,
    target: (Option<String>, Option<String>),
    pub(crate) base: String,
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
    Loading,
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
    #[serde(default = "default_true")]
    pub(crate) auto_prune: bool,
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
    #[serde(default)]
    pub(crate) ui_metrics: UiMetrics,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            auto_prune: true,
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
            commit_box_height: default_commit_box_h(),
            unstaged_height: default_unstaged_h(),
            staged_height: default_staged_h(),
            ssh_key_path: String::new(),
            ai: ai::AiConfig::default(),
            gitlab: gitlab::GitLabConfig::default(),
            ui_metrics: UiMetrics::default(),
        }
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

#[derive(Clone, Debug)]
pub(crate) struct AiResultTab {
    pub(crate) title: String,
    pub(crate) text: String,
}

#[derive(Debug)]
pub(crate) struct GitLabMrViewerState {
    pub(crate) project_id: u64,
    pub(crate) mr: gitlab::GitLabMergeRequest,
    pub(crate) loading: bool,
    pub(crate) detail: Option<gitlab::GitLabMrDetail>,
    pub(crate) error: Option<String>,
    pub(crate) active_tab: &'static str,
    pub(crate) changes: Option<Vec<gitlab::GitLabMrChange>>,
    pub(crate) changes_error: Option<String>,
    pub(crate) changes_rx: Option<mpsc::Receiver<Result<Vec<gitlab::GitLabMrChange>, String>>>,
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
    pub(crate) log_text: Option<String>,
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
    pub(crate) project_id: u64,
    pub(crate) issue: gitlab::GitLabIssue,
    pub(crate) loading: bool,
    pub(crate) detail: Option<gitlab::GitLabIssueDetail>,
    pub(crate) error: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct UndoEntry {
    pub(crate) label: String,
    pub(crate) prev_head: String,
    pub(crate) prev_branch: String,
    pub(crate) after_head: String,
    pub(crate) after_branch: String,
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

    fn to_window_bounds(&self, cx: &gpui::App) -> WindowBounds {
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
    paths: Vec<String>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    additional_windows: Vec<SavedWorkspaceWindow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    launchpad_pinned: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    launchpad_snoozed: Vec<String>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct SavedWorkspaceWindow {
    active: String,
    open_tabs: Vec<String>,
    bounds: Option<SavedWindowBounds>,
}

impl SavedWorkspaceWindow {
    fn apply(self, session: &mut Session) {
        session.active = self.active;
        session.open_tabs = self.open_tabs;
        session.window_bounds = self.bounds;
    }
}

impl Session {
    fn load() -> Self {
        std::fs::read_to_string(session_file_path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn write(&self) {
        let path = session_file_path();
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        if let Ok(mut file) = tempfile::NamedTempFile::new_in(directory) {
            if serde_json::to_writer_pretty(file.as_file_mut(), self).is_ok() {
                let _ = file.persist(path);
            }
        }
    }

    fn workspace_window(&self) -> SavedWorkspaceWindow {
        SavedWorkspaceWindow {
            active: self.active.clone(),
            open_tabs: self.open_tabs.clone(),
            bounds: self.window_bounds,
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

type TaskResult = Result<(String, Result<Option<git::Repo>, String>), String>;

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
    retry_ctx: Option<RetryContext>,
}
#[derive(Default)]
struct Dialog {
    remote_branch_target: Option<Result<(String, String, String), String>>,
    ref_snapshot: Option<(String, Option<String>)>,
    discard_file_snapshot: Option<Result<git::DiscardFileSnapshot, String>>,
    stash_snapshot: Option<Vec<String>>,
    history_target: Option<(String, Option<String>)>,
    pending_operation: Option<git::PendingOperation>,
    repository: Option<String>,
    kind: String,
    value: String,
    extra: String,
    stash_staged_only: bool,
    restore_stash_index: bool,
    no_commit: bool,
    merge_mode: u8, // 0 = default, 1 = --no-ff, 2 = --ff-only, 3 = --squash
    shallow_clone: bool,
    sparse_checkout: bool,
    clone_branch: Option<String>,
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
    summary: String,
    description: String,
    notice: String,
    error: bool,
    task: Option<Task>,
    pending_auth_retry: Option<RetryContext>,
    dialog: Option<Dialog>,
    pending_pick: Option<PendingPick>,
    picker_active: bool,
    settings: bool,
    identity_name: String,
    identity_email: String,
    shot: Option<String>,
    shot_diff: Option<(String, String)>,
    tab: String,
    commit_files: Vec<String>,
    commit_file_statuses: HashMap<String, char>,
    commit_file_stats: HashMap<String, (usize, usize)>,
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
    comparison_hunk: Option<usize>,
    comparison_data: Option<std::rc::Rc<workspace::ComparisonData>>,
    graph_cache: Option<(String, usize, std::rc::Rc<workspace::GraphCache>)>,
    comparison_list: gpui::ListState,
    history_scroll: gpui::UniformListScrollHandle,
    file_view_scroll: gpui::UniformListScrollHandle,
    blame_scroll: gpui::UniformListScrollHandle,
    pub(crate) file_minimap_bounds: std::rc::Rc<std::cell::Cell<(f32, f32)>>,
    pub(crate) ai_compose: Option<AiComposeState>,
    diff_scroll: ScrollHandle,
    editor_vscroll: ScrollHandle,
    editor_hscroll: ScrollHandle,
    editor_reveal_cursor: std::rc::Rc<std::cell::Cell<bool>>,
    whitespace_diff: Option<Result<String, String>>,
    merge: Option<git::ConflictEdit>,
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
    sidebar_collapsed: bool,
    inspector_collapsed: bool,
    sidebar_sections: HashSet<&'static str>,
    sidebar_section_heights: HashMap<&'static str, f32>,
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
    git_console_active: bool,
    last_console_version: u64,
    git_console_scroll: ScrollHandle,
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
    detached_window: bool,
    grep_open: bool,
    grep_query: String,
    grep_results: Vec<(String, usize, String)>,
    file_filter: String,
    resizing: Option<(ResizeTarget, f32, f32)>,
    staging_resize_next_initial: Option<f32>,
    working_files_height: std::rc::Rc<std::cell::Cell<f32>>,
    commit_resize_wf_initial: f32,
    dragging_text: Option<(Field, gpui::TextLayout, bool)>,
    active_text_layout: std::rc::Rc<std::cell::RefCell<Option<(Field, gpui::TextLayout)>>>,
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
    ai_result_tab: Option<AiResultTab>,
    sample_mr_pending: bool,
    dragging_slider: Option<(UiMetricKey, f32, f32)>,
    dragging_graph_col: Option<GraphColumn>,
    hover_graph_col: Option<GraphColumn>,
    dragging_diff_ruler: Option<(f32, f32, f32)>,
    diff_ruler_bounds: std::rc::Rc<std::cell::Cell<(f32, f32)>>,
    diff_hscroll: f32,
    dragging_diff_hscroll: Option<(f32, f32, f32)>,
    diff_scroll_axis: Option<(bool, std::time::Instant)>,
    pending_diff_scroll: Option<gpui::ListOffset>,
    ai_busy: bool,
    ai_generation_toast: Option<u64>,
    ai_show_key: bool,
    ai_fetching_models: bool,
    ai_fetched_models: Vec<String>,
    gitlab_token_input: String,
    gitlab_has_saved_token: bool,
    gitlab_keychain_checked_url: String,
    gitlab_show_token: bool,
    gitlab_testing: bool,
    gitlab_test_status: Option<(bool, String)>,
    gitlab_last_tested_user: Option<(String, String, Option<String>)>,
    gitlab_repo_state: gitlab::GitLabRepoState,
    gitlab_repo_checked_root: String,
    gitlab_refresh_progress: Option<GitLabRefreshProgress>,
    gitlab_cache: gitlab::GitLabProjectCache,
    gitlab_bg_rx: Option<
        mpsc::Receiver<(
            String,
            gitlab::DetectedRemote,
            Result<gitlab::GitLabProject, String>,
        )>,
    >,
    gitlab_mrs: Vec<gitlab::GitLabMergeRequest>,
    gitlab_mrs_loading: bool,
    gitlab_mrs_error: Option<String>,
    gitlab_mrs_open: bool,
    gitlab_mrs_filter: &'static str,
    gitlab_mrs_bg_rx: Option<mpsc::Receiver<(String, Result<Vec<gitlab::GitLabMergeRequest>, String>)>>,
    gitlab_mr_viewer: Option<GitLabMrViewerState>,
    gitlab_mr_detail_rx: Option<mpsc::Receiver<(u64, u64, Result<gitlab::GitLabMrDetail, String>)>>,
    gitlab_pipelines_by_sha: HashMap<String, Vec<gitlab::GitLabPipeline>>,
    gitlab_pipelines_bg_rx:
        Option<mpsc::Receiver<(String, Result<Vec<gitlab::GitLabPipeline>, String>)>>,
    gitlab_pipeline_viewer: Option<GitLabPipelineViewerState>,
    gitlab_pipeline_jobs_rx:
        Option<mpsc::Receiver<(u64, u64, bool, Result<Vec<gitlab::GitLabJob>, String>)>>,
    gitlab_job_log_rx: Option<mpsc::Receiver<(u64, u64, Result<String, String>)>>,
    gitlab_issues: Vec<gitlab::GitLabIssue>,
    gitlab_issues_loading: bool,
    gitlab_issues_error: Option<String>,
    gitlab_issues_open: bool,
    gitlab_issues_filter: &'static str,
    gitlab_issues_bg_rx: Option<
        mpsc::Receiver<(String, &'static str, Result<Vec<gitlab::GitLabIssue>, String>)>,
    >,
    gitlab_issue_viewer: Option<GitLabIssueViewerState>,
    gitlab_issue_detail_rx:
        Option<mpsc::Receiver<(u64, u64, Result<gitlab::GitLabIssueDetail, String>)>>,
    repo_mgmt_tab: &'static str,
    gitlab_browse_projects: Vec<gitlab::GitLabProject>,
    gitlab_browse_loading: bool,
    gitlab_browse_error: Option<String>,
    gitlab_browse_loaded: bool,
    gitlab_browse_rx: Option<mpsc::Receiver<Result<Vec<gitlab::GitLabProject>, String>>>,
    launchpad_section: &'static str,
    launchpad_involvement: &'static str,
    launchpad_search: String,
    launchpad_data: Option<gitlab::GitLabLaunchpadData>,
    launchpad_loading: bool,
    launchpad_error: Option<String>,
    launchpad_last_updated: Option<String>,
    launchpad_rx: Option<mpsc::Receiver<Result<gitlab::GitLabLaunchpadData, String>>>,
    launchpad_selected_mr: Option<gitlab::GitLabMergeRequest>,
    launchpad_mr_discussions: HashMap<String, Vec<gitlab::GitLabDiscussion>>,
    launchpad_mr_discussions_loading: Option<String>,
    launchpad_mr_discussions_error: Option<(String, String)>,
    launchpad_mr_discussions_rx:
        Option<mpsc::Receiver<(String, Result<Vec<gitlab::GitLabDiscussion>, String>)>>,
    launchpad_clone_url_rx: Option<mpsc::Receiver<(String, Result<String, String>)>>,
    gitlab_last_pipeline_poll: std::time::Instant,
    gitlab_last_jobs_poll: std::time::Instant,
    gitlab_push_pipeline_checks: Vec<std::time::Instant>,
    gitlab_last_mr_poll: std::time::Instant,
    gitlab_last_issue_poll: std::time::Instant,
    last_repo_fingerprint: Option<(String, String)>,
    last_sync_check: std::time::Instant,
    bg_sync_rx: Option<mpsc::Receiver<(String, String, Option<git::Repo>)>>,
    /// File-event watcher for the open repository; Git runs only after events.
    repo_watcher: Option<watch::RepoWatcher>,
    /// Root whose watcher could not start, so the app falls back to timed checks.
    repo_watch_failed: Option<String>,
    sync_retry_at: Option<std::time::Instant>,
    sync_retry_delay: Duration,
    /// True only when the user explicitly invoked Refresh Repository (not internal refreshes).
    manual_refresh_toast: bool,
}
fn session_file_path() -> std::path::PathBuf {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    if manifest_dir.exists() {
        return manifest_dir.join("session.json");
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
        if !detached_window {
            git::set_selected_ssh_key(&session.preferences.ssh_key_path);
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
            summary: String::new(),
            description: String::new(),
            notice: "Ready · Your work stays yours".into(),
            error: false,
            task: None,
            pending_auth_retry: None,
            dialog: None,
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
            comparison_hunk: None,
            comparison_data: None,
            graph_cache: None,
            comparison_list: gpui::ListState::new(0, gpui::ListAlignment::Top, px(100.)),
            history_scroll: gpui::UniformListScrollHandle::new(),
            file_view_scroll: gpui::UniformListScrollHandle::new(),
            blame_scroll: gpui::UniformListScrollHandle::new(),
            file_minimap_bounds: std::rc::Rc::new(std::cell::Cell::new((0.0, 1.0))),
            ai_compose: None,
            diff_scroll: ScrollHandle::new(),
            editor_vscroll: ScrollHandle::new(),
            editor_hscroll: ScrollHandle::new(),
            editor_reveal_cursor: std::rc::Rc::new(std::cell::Cell::new(false)),
            whitespace_diff: None,
            merge: None,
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
            sidebar_collapsed: false,
            inspector_collapsed: false,
            sidebar_sections: HashSet::from(["LOCAL", "REMOTE"]),
            sidebar_section_heights: HashMap::new(),
            sidebar_resize_next_initial: 162.0,
            repo_mgmt_sections: HashSet::from([
                "Open repositories",
                "Favorites",
                "Recent repositories",
                "All repositories",
            ]),
            prefs_section: "General",
            prefs_initial_commits_text: "2000".into(),
            prefs_ai_timeout_text: "60".into(),
            prefs_ai_max_tokens_text: "4096".into(),
            prefs_ai_max_prompt_text: "100000".into(),
            git_version: git::git_version(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            terminal_open: false,
            git_console_active: false,
            last_console_version: 0,
            git_console_scroll: ScrollHandle::new(),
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
            detached_window,
            grep_open: false,
            grep_query: String::new(),
            grep_results: Vec::new(),
            file_filter: String::new(),
            resizing: None,
            staging_resize_next_initial: None,
            working_files_height: std::rc::Rc::new(std::cell::Cell::new(0.0)),
            commit_resize_wf_initial: 0.0,
            dragging_text: None,
            active_text_layout: std::rc::Rc::new(std::cell::RefCell::new(None)),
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
            sample_mr_pending: false,
            dragging_slider: None,
            dragging_graph_col: None,
            hover_graph_col: None,
            dragging_diff_ruler: None,
            diff_ruler_bounds: std::rc::Rc::new(std::cell::Cell::new((172.0, 720.0))),
            diff_hscroll: 0.0,
            dragging_diff_hscroll: None,
            diff_scroll_axis: None,
            pending_diff_scroll: None,
            ai_busy: false,
            ai_generation_toast: None,
            ai_show_key: false,
            ai_fetching_models: false,
            ai_fetched_models: Vec::new(),
            gitlab_token_input: String::new(),
            gitlab_has_saved_token: false,
            gitlab_keychain_checked_url: String::new(),
            gitlab_show_token: false,
            gitlab_testing: false,
            gitlab_test_status: None,
            gitlab_last_tested_user: None,
            gitlab_repo_state: gitlab::GitLabRepoState::NotConfigured,
            gitlab_repo_checked_root: String::new(),
            gitlab_refresh_progress: None,
            gitlab_cache: gitlab::GitLabProjectCache::default(),
            gitlab_bg_rx: None,
            gitlab_mrs: Vec::new(),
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
            gitlab_issues: Vec::new(),
            gitlab_issues_loading: false,
            gitlab_issues_error: None,
            gitlab_issues_open: true,
            gitlab_issues_filter: "Open",
            gitlab_issues_bg_rx: None,
            gitlab_issue_viewer: None,
            gitlab_issue_detail_rx: None,
            repo_mgmt_tab: "Local",
            gitlab_browse_projects: Vec::new(),
            gitlab_browse_loading: false,
            gitlab_browse_error: None,
            gitlab_browse_loaded: false,
            gitlab_browse_rx: None,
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
            last_sync_check: std::time::Instant::now(),
            bg_sync_rx: None,
            repo_watcher: None,
            repo_watch_failed: None,
            sync_retry_at: None,
            sync_retry_delay: SYNC_RETRY_MIN,
            manual_refresh_toast: false,
        };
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
            .effective_max_prompt_chars()
            .to_string();
        let is_git_dir = |p: &str| {
            !p.is_empty()
                && git::is_own_git_repo_root(p)
        };
        app.session.open_tabs.retain(|p| is_git_dir(p));
        if !detached_window && !app.session.preferences.remember_tabs {
            app.session.open_tabs.clear();
            app.session.active.clear();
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
            self.session.write();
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
        if self.task.is_some() {
            return;
        }
        let undo_before = if self.real() && self.repo.root == path && (!args.is_empty() || interactive_rebase.is_some()) {
            git::head_sha(&path).map(|sha| (sha, git::current_branch(&path).unwrap_or_else(|| "Detached HEAD".into())))
        } else {
            None
        };
        let (tx, rx) = mpsc::channel();
        self.notice = label.into();
        self.error = false;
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
            "Fetch" | "Fetch All" | "Fetch remote" => {
                self.show_toast(
                    ToastVariant::Loading,
                    "Fetching…",
                    "Fetching latest changes from remote",
                    30_000,
                );
            }
            _ => {}
        }
        let default_limit = if self.session.preferences.show_all_commits
            || !self.session.preferences.lazy_load_commits
        {
            100_000
        } else {
            self.session.preferences.initial_commits.max(500)
        };
        let limit = if self.repo.root == path && label != "Reload graph" {
            self.repo.commits.len().max(default_limit)
        } else {
            default_limit
        };
        let discard_all = label == "Discard all changes";
        let reset = matches!(label, "Reset Soft" | "Reset Mixed" | "Reset Hard");
        let hard_reset = label == "Reset Hard";
        let drop_commit = label == "Drop commit";
        let existing_repo = self.real() && self.repo.root == path && label != "Initialize repository";
        let history_action = matches!(args.first().map(String::as_str), Some("merge" | "rebase" | "cherry-pick" | "revert"));
        let operation_control = matches!(label, "Abort operation" | "Skip commit") || label.starts_with("Continue ");
        let expected_operation = self.repo.pending_operation;
        let history_target = (reset || drop_commit || discard_all || history_action || operation_control)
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
        let stash_snapshot = match args.as_slice() {
            [tool, operation, ..] if tool == "stash"
                && matches!(operation.as_str(), "apply" | "pop" | "drop" | "clear" | "branch") =>
            {
                Some(self.repo.stash_ids.clone())
            }
            _ => None,
        };
        let is_network_action = matches!(args.first().map(String::as_str), Some("fetch" | "pull" | "push" | "submodule"))
            || matches!((args.first().map(String::as_str), args.get(1).map(String::as_str)), (Some("remote"), Some("prune")));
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
        let protect_staging = label.starts_with("Stage ")
            || label.starts_with("Unstage ")
            || matches!(label, "Restore file" | "Commit");
        std::thread::spawn(move || {
            let result = (|| {
                if existing_repo && !git::is_own_git_repo_root(&path) {
                    return Err("The repository moved or is unavailable. Reopen it before continuing.".into());
                }
                if let Some(entry) = undo_entry {
                    let (head, branch, target_head, target_branch) = if undo_direction < 0 {
                        (&entry.after_head, &entry.after_branch, &entry.prev_head, &entry.prev_branch)
                    } else {
                        (&entry.prev_head, &entry.prev_branch, &entry.after_head, &entry.after_branch)
                    };
                    git::guard_undo_redo(&path, head, branch)?;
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
                    git::guard_history_operation(&path)?;
                    upstream.configure(&path, |args| git::run_network_action(&path, args))?;
                }
                if let Some(expected) = &pull_target {
                    git::guard_history_target(&path, expected)?;
                }
                let out = if discard_all {
                    git::discard_all_changes(&path)?
                } else if let Some(state) = interactive_rebase {
                    git::guard_history_target(&path, &state.target)?;
                    let todo: Vec<_> = state.steps.iter().map(|step| format!("{} {}", step.action, step.sha)).collect();
                    let rewords: Vec<_> = state
                        .steps
                        .iter()
                        .filter(|step| step.action == "reword")
                        .map(|step| step.new_message.clone())
                        .collect();
                    git::run_interactive_rebase(&path, &state.base, &todo, &rewords)?
                } else if operation_control {
                    let operation = expected_operation.ok_or("There is no Git operation in progress.")?;
                    let flag = args.last().ok_or("Missing Git recovery action.")?;
                    git::run_operation_control(&path, operation, flag)?
                } else if args.is_empty() {
                    String::new()
                } else {
                    let args: Vec<&str> = args.iter().map(String::as_str).collect();
                    if protect_staging {
                        let paths = args.iter().position(|arg| *arg == "--")
                            .map_or(&[][..], |separator| &args[separator + 1..]);
                        git::guard_staging_conflicts(&path, paths)?;
                    }
                    if matches!(args.first(), Some(&("fetch" | "pull" | "push" | "submodule")))
                        || matches!((args.first(), args.get(1)), (Some(&"remote"), Some(&"prune")))
                    {
                        git::run_network_action(&path, &args)?
                    } else if history_action {
                        git::run_history_action(&path, &args)?
                    } else {
                        git::run(&path, &args)?
                    }
                };
                let repo = if reload {
                    git::load_with_history(&path, limit).map(Some)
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
            retry_ctx,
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
        let args = mode.args(self.session.preferences.auto_prune);
        self.action(mode.action_name(), &args);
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
        if !self.real() || self.task.is_some() {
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
        if let Err(error) = git::guard_undo_redo(&root, expected_head, expected_branch) {
            self.notice = error;
            self.error = true;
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
            vec!["reset".into(), "--mixed".into(), "--no-recurse-submodules".into(), target_head.clone()]
        };
        let mut args = args;
        if args[0] == "switch" {
            args.splice(1..1, ["--no-overwrite-ignore".into(), "--no-guess".into(), "--no-recurse-submodules".into()]);
        }
        self.start_git_task(
            &format!("{verb} {}", entry.label), root, args, true, direction, None, None,
        );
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
        match terminal::PtyTerminal::spawn(&cwd, &shell, 14, 110) {
            Ok(pty) => {
                self.terminals.push(pty);
                self.active_terminal = self.terminals.len() - 1;
                self.git_console_active = false;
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
                self.active_terminal = self.active_terminal.min(self.terminals.len() - 1);
            }
        }
    }

    fn open_git_console(&mut self) {
        self.terminal_open = true;
        self.git_console_active = true;
        // Newest command sits at the bottom, so opening the console starts there.
        self.git_console_scroll.scroll_to_bottom();
        self.last_console_version = git::console_version();
        if self.editing == Some(Field::Terminal) {
            self.editing = None;
        }
    }

    pub(crate) fn poll_bg_sync(&mut self) -> bool {
        if let Some(rx) = &self.bg_sync_rx {
            match rx.try_recv() {
                Ok((root, fp, maybe_repo)) => {
                    self.bg_sync_rx = None;
                    if !self.real() || self.repo.root != root || self.task.is_some() {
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
        let console_dirty = self.git_console_active && ver != self.last_console_version;
        if console_dirty {
            self.last_console_version = ver;
            if self.session.preferences.git_console_autoscroll {
                self.git_console_scroll.scroll_to_bottom();
            }
        }
        pty_dirty || console_dirty
    }

    fn show_launchpad(&mut self) {
        self.editing = None;
        self.hovered_tab = None;
        self.settings = false;
        self.tab = "Launchpad".into();
        if self.session.preferences.gitlab.enabled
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
        if self.launchpad_rx.is_some() {
            return;
        }
        if !force && self.launchpad_data.is_some() {
            return;
        }
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            self.launchpad_error = Some("Invalid GitLab server URL".into());
            return;
        };
        let token = match gitlab::load_token_keychain(&server_url) {
            Ok(Some(tok)) => {
                self.gitlab_has_saved_token = true;
                self.gitlab_keychain_checked_url = server_url.clone();
                tok
            }
            Ok(None) => {
                self.gitlab_has_saved_token = false;
                self.launchpad_error = Some(
                    "Connect your GitLab account in Preferences → Integrations first.".into(),
                );
                return;
            }
            Err(err) => {
                self.launchpad_error = Some(err);
                return;
            }
        };
        self.launchpad_loading = true;
        self.launchpad_error = None;
        let cached_user = self.session.preferences.gitlab.connected_username.clone();
        let (tx, rx) = mpsc::channel();
        self.launchpad_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_launchpad(&server_url, &token, cached_user.as_deref());
            let _ = tx.send(res);
        });
    }

    pub(crate) fn select_launchpad_mr(&mut self, mr: gitlab::GitLabMergeRequest) {
        let key = mr.launchpad_key();
        let project_id = mr.project_id;
        let iid = mr.iid;
        self.launchpad_selected_mr = Some(mr);
        if self.launchpad_mr_discussions.contains_key(&key)
            || self.launchpad_mr_discussions_loading.as_deref() == Some(key.as_str())
        {
            return;
        }
        if project_id == 0 {
            return;
        }
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            self.launchpad_mr_discussions_error =
                Some((key, "Invalid GitLab server URL".into()));
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            self.launchpad_mr_discussions_error =
                Some((key, "No GitLab token saved in Keychain".into()));
            return;
        };
        self.launchpad_mr_discussions_loading = Some(key.clone());
        self.launchpad_mr_discussions_error = None;
        let (tx, rx) = mpsc::channel();
        self.launchpad_mr_discussions_rx = Some(rx);
        std::thread::spawn(move || {
            let res =
                gitlab::fetch_merge_request_discussions(&server_url, &token, project_id, iid);
            let _ = tx.send((key, res));
        });
    }

    pub(crate) fn clone_launchpad_mr_repo(&mut self, mr: &gitlab::GitLabMergeRequest) {
        let fallback_url = mr.clone_url_fallback();
        let source_branch = mr.source_branch.trim().to_string();
        let project_id = mr.project_id;
        self.dialog("Clone repository", &fallback_url);
        if let Some(d) = self.dialog.as_mut() {
            if !source_branch.is_empty() {
                d.clone_branch = Some(source_branch);
            }
        }
        // Upgrade the fallback HTTPS URL to the project's preferred clone URL (SSH/HTTP)
        // in the background if the user has not edited the URL field.
        if project_id == 0 {
            return;
        }
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            return;
        };
        let expected_fallback = fallback_url;
        let (tx, rx) = mpsc::channel();
        self.launchpad_clone_url_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_project_by_id(&server_url, &token, project_id)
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
        for path in all_paths {
            if std::path::Path::new(&path).exists() {
                self.repo_summaries
                    .insert(path.clone(), git::repo_summary(&path));
            }
        }
    }

    fn close_repo_tab(&mut self, path: &str, window: &mut gpui::Window, cx: &mut Context<Self>) {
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
        self.capture_window_bounds(window);
        if self.detached_window && last_workspace {
            let mut session = Session::load();
            self.session.workspace_window().apply(&mut session);
            session.additional_windows.clear();
            session.write();
        } else {
            self.save();
        }
    }

    pub(crate) fn close_other_repo_tabs(&mut self, keep_path: &str) {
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
            PendingPick::CloneDest => gpui::PathPromptOptions {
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
            Ok((base.trim().to_string(), target, commits))
        })();
        match context {
            Ok((base, target, commits)) if !commits.is_empty() => {
                self.interactive_rebase = Some(InteractiveRebaseState {
                    base, target, root: self.repo.root.clone(),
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
        if !self.real() || self.task.is_some() {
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
        let limit = self.repo.commits.len().max(2000);
        let mut count = 0usize;
        for branch in branches {
            if let Ok(ids) = git::branch_exclusive_commit_ids(&self.repo.root, &Self::branch_ref(&branch, remote), limit) {
                self.hidden_branches.insert(branch, ids);
                count += 1;
            }
        }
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
        self.grep_open = true;
        self.editing = Some(Field::GrepQuery);
        self.cursor = self.grep_query.len();
        self.selection_anchor = self.cursor;
    }

    fn run_grep(&mut self) {
        if !self.real() {
            return;
        }
        match git::grep_files(&self.repo.root, &self.grep_query) {
            Ok(results) => {
                self.grep_results = results;
                self.error = false;
            }
            Err(err) => {
                self.notice = err;
                self.error = true;
            }
        }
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
            retry_ctx: None,
        });
    }

    pub(crate) fn jump_to_ref(&mut self, ref_name: &str) {
        if !self.real() {
            return;
        }
        let target_spec = format!("{ref_name}^{{commit}}");
        if let Ok(sha) = git::run(&self.repo.root, &["rev-parse", "--verify", "--end-of-options", &target_spec]) {
            let sha = sha.trim();
            if let Some(idx) = self.repo.commits.iter().position(|c| c.id == sha) {
                self.select_commit(idx);
                self.scroll_history_to_commit(idx);
                return;
            }
        }
        // Fallback: match by ref label in loaded commits
        if let Some(idx) = self
            .repo
            .commits
            .iter()
            .position(|c| c.refs.split(',').any(|r| {
                let t = r.trim().strip_prefix("HEAD -> ").unwrap_or(r.trim());
                let t = t.strip_prefix("tag: ").unwrap_or(t);
                t == ref_name
            }))
        {
            self.select_commit(idx);
        }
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
        if self.task.is_some() {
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
            vec!["rm", "--cached", "--ignore-unmatch", "-r", "--", path]
                .iter()
                .map(|s| s.to_string())
                .collect()
        } else {
            args.iter().map(|s| s.to_string()).collect()
        };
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
        let gl_toast = self.gitlab_refresh_progress.as_ref().map(|p| p.toast_id);
        self.toasts.retain(|t| {
            t.variant != ToastVariant::Loading
                || Some(t.id) == self.ai_generation_toast
                || Some(t.id) == gl_toast
        });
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
            self.toasts.remove(0);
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
                    format!("Updated remotes for repository"),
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
            "Refreshing GitLab…",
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

    fn update_gitlab_refresh_toast(&mut self) {
        let Some(prog) = self.gitlab_refresh_progress.clone() else {
            return;
        };
        if prog.mrs_done && prog.pipelines_done && prog.issues_done {
            self.gitlab_refresh_progress = None;
            let mr_n = self.gitlab_mrs.len();
            let pipe_n: usize = self.gitlab_pipelines_by_sha.values().map(Vec::len).sum();
            let issue_n = self.gitlab_issues.len();
            let summary = if let Some(err) = prog.error {
                format!("{mr_n} MRs · {pipe_n} pipelines · {issue_n} issues ({err})")
            } else {
                format!("{mr_n} MRs · {pipe_n} pipelines · {issue_n} issues")
            };
            self.toasts.retain(|t| t.id != prog.toast_id);
            self.push_toast(ToastVariant::Success, "GitLab Refreshed", summary.clone(), 3500);
            self.notice = format!("GitLab refreshed · {summary}");
            self.error = false;
            return;
        }
        let mut parts: Vec<&'static str> = Vec::new();
        if prog.mrs_done {
            parts.push("MRs ✓");
        } else {
            parts.push("MRs…");
        }
        if prog.pipelines_done {
            parts.push("Pipelines ✓");
        } else {
            parts.push("Pipelines…");
        }
        if prog.issues_done {
            parts.push("Issues ✓");
        } else {
            parts.push("Issues…");
        }
        let status = parts.join(" · ");
        if let Some(t) = self.toasts.iter_mut().find(|t| t.id == prog.toast_id) {
            t.content = status;
        }
    }

    fn fail_gitlab_refresh_toast(&mut self, err: String) {
        if let Some(prog) = self.gitlab_refresh_progress.take() {
            self.toasts.retain(|t| t.id != prog.toast_id);
            self.push_toast(ToastVariant::Error, "GitLab Refresh Failed", err.clone(), 5000);
            self.notice = err;
            self.error = true;
        }
    }

    pub(crate) fn refresh_workspace_and_gitlab(&mut self) {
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

    pub(crate) fn poll_gitlab_timers(&mut self) -> bool {
        if !self.session.preferences.gitlab.enabled
            || self.repo.root != self.gitlab_repo_checked_root
            || !matches!(
                self.gitlab_repo_state,
                gitlab::GitLabRepoState::Connected { .. }
            )
        {
            return false;
        }
        let cfg = &self.session.preferences.gitlab;
        let pipe_secs = cfg.pipeline_poll_secs;
        let mr_secs = cfg.mr_poll_secs;
        let issue_secs = cfg.issue_poll_secs;
        let mut started = false;

        let now = std::time::Instant::now();
        let push_check_due = self
            .gitlab_push_pipeline_checks
            .last()
            .is_some_and(|deadline| *deadline <= now);
        let pipeline_poll_due = pipe_secs > 0
            && self.gitlab_last_pipeline_poll.elapsed() >= Duration::from_secs(pipe_secs);
        if self.gitlab_pipelines_bg_rx.is_none() && (push_check_due || pipeline_poll_due) {
            self.gitlab_push_pipeline_checks.retain(|deadline| *deadline > now);
            self.fetch_gitlab_pipelines();
            started = true;
        }
        if pipe_secs > 0
            && self
                .gitlab_pipeline_viewer
                .as_ref()
                .is_some_and(|viewer| !viewer.final_jobs_loaded)
            && self.gitlab_pipeline_jobs_rx.is_none()
            && self.gitlab_last_jobs_poll.elapsed() >= Duration::from_secs(pipe_secs)
        {
            self.fetch_open_gitlab_pipeline_jobs();
            started = true;
        }
        if mr_secs > 0
            && self.gitlab_mrs_bg_rx.is_none()
            && self.gitlab_last_mr_poll.elapsed() >= Duration::from_secs(mr_secs)
        {
            self.fetch_gitlab_merge_requests();
            started = true;
        }
        if issue_secs > 0
            && self.gitlab_issues_bg_rx.is_none()
            && self.gitlab_last_issue_poll.elapsed() >= Duration::from_secs(issue_secs)
        {
            self.fetch_gitlab_issues();
            started = true;
        }
        started
    }

    pub(crate) fn has_pending_gitlab_work(&self) -> bool {
        self.gitlab_bg_rx.is_some()
            || self.gitlab_mrs_bg_rx.is_some()
            || self.gitlab_mr_detail_rx.is_some()
            || self.gitlab_mr_viewer.as_ref().is_some_and(|viewer| viewer.changes_rx.is_some())
            || self.gitlab_pipelines_bg_rx.is_some()
            || self.gitlab_pipeline_jobs_rx.is_some()
            || self.gitlab_job_log_rx.is_some()
            || self.gitlab_issues_bg_rx.is_some()
            || self.gitlab_issue_detail_rx.is_some()
            || self.gitlab_browse_rx.is_some()
            || self.launchpad_rx.is_some()
            || self.launchpad_mr_discussions_rx.is_some()
            || self.launchpad_clone_url_rx.is_some()
            || (self.real() && self.repo.root != self.gitlab_repo_checked_root)
    }

    fn poll(&mut self) -> bool {
        let now = std::time::Instant::now();
        let prev_toasts = self.toasts.len();
        self.toasts.retain(|t| {
            t.variant == ToastVariant::Loading
                || now.duration_since(t.created_at).as_millis() < u128::from(t.duration_ms)
        });
        let changed = self.toasts.len() != prev_toasts || !self.toasts.is_empty();
        let mut gitlab_changed = false;
        if let Some(rx) = self.gitlab_bg_rx.as_ref() {
            match rx.try_recv() {
                Ok((root, remote, res)) => {
                    self.gitlab_bg_rx = None;
                    gitlab_changed = true;
                    if root == self.repo.root {
                        match res {
                            Ok(project) => {
                                if let Ok(norm) =
                                    gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
                                {
                                    self.gitlab_cache.insert(
                                        &norm,
                                        &remote.project_path,
                                        project.clone(),
                                    );
                                }
                                self.gitlab_repo_state = gitlab::GitLabRepoState::Connected {
                                    remote,
                                    project,
                                };
                                self.fetch_gitlab_merge_requests();
                                self.fetch_gitlab_pipelines();
                                self.fetch_gitlab_issues();
                                self.update_gitlab_refresh_toast();
                            }
                            Err(message) => {
                                let err_copy = message.clone();
                                self.gitlab_repo_state = gitlab::GitLabRepoState::Error {
                                    remote,
                                    message,
                                };
                                self.gitlab_mrs.clear();
                                self.gitlab_mrs_loading = false;
                                self.gitlab_pipelines_by_sha.clear();
                                self.gitlab_issues.clear();
                                self.gitlab_issues_loading = false;
                                self.fail_gitlab_refresh_toast(err_copy);
                            }
                        }
                    } else if let Some(prog) = self.gitlab_refresh_progress.take() {
                        self.toasts.retain(|t| t.id != prog.toast_id);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_bg_rx = None;
                }
            }
        }
        if let Some(rx) = self.gitlab_mrs_bg_rx.as_ref() {
            match rx.try_recv() {
                Ok((root, res)) => {
                    self.gitlab_mrs_bg_rx = None;
                    self.gitlab_mrs_loading = false;
                    gitlab_changed = true;
                    if root == self.repo.root {
                        match res {
                            Ok(mrs) => {
                                self.gitlab_mrs = mrs;
                                self.gitlab_mrs_error = None;
                            }
                            Err(err) => {
                                if let Some(p) = self.gitlab_refresh_progress.as_mut() {
                                    if p.error.is_none() {
                                        p.error = Some(err.clone());
                                    }
                                }
                                self.gitlab_mrs_error = Some(err);
                            }
                        }
                        if let Some(p) = self.gitlab_refresh_progress.as_mut() {
                            p.mrs_done = true;
                        }
                        self.update_gitlab_refresh_toast();
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_mrs_bg_rx = None;
                    self.gitlab_mrs_loading = false;
                }
            }
        }
        if let Some(rx) = self.gitlab_mr_detail_rx.as_ref() {
            match rx.try_recv() {
                Ok((proj_id, iid, res)) => {
                    self.gitlab_mr_detail_rx = None;
                    gitlab_changed = true;
                    if let Some(viewer) = self.gitlab_mr_viewer.as_mut() {
                        if viewer.project_id == proj_id && viewer.mr.iid == iid {
                            viewer.loading = false;
                            match res {
                                Ok(detail) => {
                                    viewer.mr = detail.mr.clone();
                                    viewer.detail = Some(detail);
                                    viewer.error = None;
                                }
                                Err(err) => {
                                    viewer.error = Some(err);
                                }
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_mr_detail_rx = None;
                    if let Some(viewer) = self.gitlab_mr_viewer.as_mut() {
                        viewer.loading = false;
                    }
                }
            }
        }
        if let Some(viewer) = self.gitlab_mr_viewer.as_mut() {
            if let Some(rx) = viewer.changes_rx.as_ref() {
                let result = match rx.try_recv() {
                    Ok(result) => Some(result),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Some(Err("Could not load GitLab merge request changes".into()))
                    }
                };
                if let Some(result) = result {
                    viewer.changes_rx = None;
                    gitlab_changed = true;
                    match result {
                        Ok(changes) => viewer.changes = Some(changes),
                        Err(error) => viewer.changes_error = Some(error),
                    }
                }
            }
        }
        if let Some(rx) = self.gitlab_pipelines_bg_rx.as_ref() {
            match rx.try_recv() {
                Ok((root, res)) => {
                    self.gitlab_pipelines_bg_rx = None;
                    gitlab_changed = true;
                    if root == self.repo.root {
                        match res {
                            Ok(pipelines) => {
                                let by_sha = &mut self.gitlab_pipelines_by_sha;
                                for pipeline in pipelines {
                                    if pipeline.sha.is_empty() {
                                        continue;
                                    }
                                    let entries = by_sha.entry(pipeline.sha.clone()).or_default();
                                    if let Some(existing) = entries.iter_mut().find(|p| p.id == pipeline.id) {
                                        *existing = pipeline;
                                    } else {
                                        entries.push(pipeline);
                                    }
                                    entries.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                                }
                                if let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() {
                                    if let Some(updated) = by_sha
                                        .get(&viewer.pipeline.sha)
                                        .and_then(|pipelines| {
                                            pipelines.iter().find(|p| p.id == viewer.pipeline.id)
                                        })
                                    {
                                        if !gitlab::ci_status_is_finished(&updated.status) {
                                            viewer.final_jobs_loaded = false;
                                        }
                                        viewer.pipeline = updated.clone();
                                    }
                                }
                            }
                            Err(err) => {
                                if let Some(p) = self.gitlab_refresh_progress.as_mut() {
                                    if p.error.is_none() {
                                        p.error = Some(err);
                                    }
                                }
                            }
                        }
                        if let Some(p) = self.gitlab_refresh_progress.as_mut() {
                            p.pipelines_done = true;
                        }
                        self.update_gitlab_refresh_toast();
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_pipelines_bg_rx = None;
                }
            }
        }
        if let Some(rx) = self.gitlab_pipeline_jobs_rx.as_ref() {
            match rx.try_recv() {
                Ok((proj_id, pipeline_id, pipeline_was_finished, res)) => {
                    self.gitlab_pipeline_jobs_rx = None;
                    gitlab_changed = true;
                    let active_proj = match &self.gitlab_repo_state {
                        gitlab::GitLabRepoState::Connected { project, .. } => Some(project.id),
                        _ => None,
                    };
                    if active_proj == Some(proj_id) {
                        if let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() {
                            if viewer.pipeline.id == pipeline_id {
                                viewer.loading_jobs = false;
                                match res {
                                    Ok(mut jobs) => {
                                        for job in &mut jobs {
                                            if let Some(previous) = viewer.jobs.iter().find(|previous| {
                                                previous.id == job.id
                                                    && gitlab::ci_status_is_finished(&previous.status)
                                            }) {
                                                job.status.clone_from(&previous.status);
                                            }
                                        }
                                        viewer.final_jobs_loaded = pipeline_was_finished;
                                        if let Some(selected) = viewer.selected_job.as_mut() {
                                            if let Some(updated) =
                                                jobs.iter().find(|job| job.id == selected.id)
                                            {
                                                *selected = updated.clone();
                                            }
                                        }
                                        viewer.jobs = jobs;
                                        viewer.jobs_error = None;
                                    }
                                    Err(err) => {
                                        viewer.jobs_error = Some(err);
                                    }
                                }
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_pipeline_jobs_rx = None;
                    if let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() {
                        viewer.loading_jobs = false;
                    }
                }
            }
        }
        if let Some(rx) = self.gitlab_job_log_rx.as_ref() {
            match rx.try_recv() {
                Ok((proj_id, job_id, res)) => {
                    self.gitlab_job_log_rx = None;
                    gitlab_changed = true;
                    let active_proj = match &self.gitlab_repo_state {
                        gitlab::GitLabRepoState::Connected { project, .. } => Some(project.id),
                        _ => None,
                    };
                    if active_proj == Some(proj_id) {
                        if let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() {
                            if viewer.selected_job.as_ref().map(|j| j.id) == Some(job_id) {
                                viewer.loading_log = false;
                                match res {
                                    Ok(log) => {
                                        viewer.log_text = Some(log);
                                        viewer.log_error = None;
                                    }
                                    Err(err) => {
                                        viewer.log_error = Some(err);
                                    }
                                }
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_job_log_rx = None;
                    if let Some(viewer) = self.gitlab_pipeline_viewer.as_mut() {
                        viewer.loading_log = false;
                    }
                }
            }
        }
        if let Some(rx) = self.gitlab_issues_bg_rx.as_ref() {
            match rx.try_recv() {
                Ok((root, state, res)) => {
                    self.gitlab_issues_bg_rx = None;
                    self.gitlab_issues_loading = false;
                    gitlab_changed = true;
                    let expected_state = if self.gitlab_issues_filter == "Closed" {
                        "closed"
                    } else {
                        "opened"
                    };
                    if root == self.repo.root && state == expected_state {
                        match res {
                            Ok(issues) => {
                                self.gitlab_issues = issues;
                                self.gitlab_issues_error = None;
                            }
                            Err(err) => {
                                if let Some(p) = self.gitlab_refresh_progress.as_mut() {
                                    if p.error.is_none() {
                                        p.error = Some(err.clone());
                                    }
                                }
                                self.gitlab_issues_error = Some(err);
                            }
                        }
                        if let Some(p) = self.gitlab_refresh_progress.as_mut() {
                            p.issues_done = true;
                        }
                        self.update_gitlab_refresh_toast();
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_issues_bg_rx = None;
                    self.gitlab_issues_loading = false;
                }
            }
        }
        if let Some(rx) = self.gitlab_issue_detail_rx.as_ref() {
            match rx.try_recv() {
                Ok((proj_id, iid, res)) => {
                    self.gitlab_issue_detail_rx = None;
                    gitlab_changed = true;
                    if let Some(viewer) = self.gitlab_issue_viewer.as_mut() {
                        if viewer.project_id == proj_id && viewer.issue.iid == iid {
                            viewer.loading = false;
                            match res {
                                Ok(detail) => {
                                    viewer.issue = detail.issue.clone();
                                    viewer.detail = Some(detail);
                                    viewer.error = None;
                                }
                                Err(err) => {
                                    viewer.error = Some(err);
                                }
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_issue_detail_rx = None;
                    if let Some(viewer) = self.gitlab_issue_viewer.as_mut() {
                        viewer.loading = false;
                    }
                }
            }
        }
        if let Some(rx) = self.gitlab_browse_rx.as_ref() {
            match rx.try_recv() {
                Ok(res) => {
                    self.gitlab_browse_rx = None;
                    self.gitlab_browse_loading = false;
                    self.gitlab_browse_loaded = true;
                    gitlab_changed = true;
                    match res {
                        Ok(projects) => {
                            self.gitlab_browse_projects = projects;
                            self.gitlab_browse_error = None;
                        }
                        Err(err) => {
                            self.gitlab_browse_error = Some(err);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.gitlab_browse_rx = None;
                    self.gitlab_browse_loading = false;
                }
            }
        }
        if let Some(rx) = self.launchpad_rx.as_ref() {
            match rx.try_recv() {
                Ok(res) => {
                    self.launchpad_rx = None;
                    self.launchpad_loading = false;
                    gitlab_changed = true;
                    match res {
                        Ok(data) => {
                            if !data.username.is_empty()
                                && self.session.preferences.gitlab.connected_username.is_none()
                            {
                                self.session.preferences.gitlab.connected_username =
                                    Some(data.username.clone());
                                self.save();
                            }
                            self.launchpad_data = Some(data);
                            self.launchpad_error = None;
                            self.launchpad_last_updated = Some(format_local_hm());
                        }
                        Err(err) => {
                            self.launchpad_error = Some(err);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.launchpad_rx = None;
                    self.launchpad_loading = false;
                }
            }
        }
        if let Some(rx) = self.launchpad_mr_discussions_rx.as_ref() {
            match rx.try_recv() {
                Ok((key, res)) => {
                    self.launchpad_mr_discussions_rx = None;
                    if self.launchpad_mr_discussions_loading.as_deref() == Some(key.as_str()) {
                        self.launchpad_mr_discussions_loading = None;
                    }
                    gitlab_changed = true;
                    match res {
                        Ok(discussions) => {
                            self.launchpad_mr_discussions.insert(key, discussions);
                            self.launchpad_mr_discussions_error = None;
                        }
                        Err(err) => {
                            self.launchpad_mr_discussions_error = Some((key, err));
                        }
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.launchpad_mr_discussions_rx = None;
                    self.launchpad_mr_discussions_loading = None;
                }
            }
        }
        if let Some(rx) = self.launchpad_clone_url_rx.as_ref() {
            match rx.try_recv() {
                Ok((expected_fallback, Ok(url))) => {
                    self.launchpad_clone_url_rx = None;
                    if !url.is_empty() {
                        if let Some(d) = self.dialog.as_mut() {
                            if d.kind == "Clone repository" && d.value == expected_fallback {
                                d.value = url;
                                if self.editing == Some(Field::Value) {
                                    self.cursor = d.value.len();
                                    self.selection_anchor = d.value.len();
                                }
                                gitlab_changed = true;
                            }
                        }
                    }
                }
                Ok((_, Err(_))) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.launchpad_clone_url_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.real() && self.repo.root != self.gitlab_repo_checked_root {
            self.detect_gitlab_project(false);
            gitlab_changed = true;
        }
        let changed = changed || gitlab_changed;
        let result = self
            .task
            .as_ref()
            .map(|task| task.rx.try_recv())
            .and_then(|result| match result {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Git operation stopped unexpectedly".into()))
                }
            });
        if let Some(r) = result {
            let Task {
                label,
                command,
                history_only,
                undo_before,
                undo_direction,
                retry_ctx,
                ..
            } = self.task.take().unwrap();
            let reload_failed = matches!(&r, Ok((_, Err(_))));
            let r = apply_history_result(
                r,
                undo_direction,
                &mut self.undo_stack,
                &mut self.redo_stack,
            );
            let r = r.map_err(|error| {
                if reload_failed {
                    format!("{label} succeeded, but repository refresh failed: {error}")
                } else {
                    error
                }
            });
            let is_commit = label == "Commit";
            if is_commit && (reload_failed || r.is_ok()) {
                if self.draft_before_amend.is_some() {
                    self.cancel_amend();
                } else {
                    self.summary.clear();
                    self.description.clear();
                }
            }
            let should_push_now = is_commit && std::mem::take(&mut self.push_after_commit);
            let log_detail = match &r {
                Ok((out, _)) => out.trim().lines().next().unwrap_or("Done").to_string(),
                Err(_) if is_commit => "Commit failed".into(),
                Err(err) => err.lines().next().unwrap_or("Failed").to_string(),
            };
            let cmd_copy = command.clone();
            if cmd_copy.starts_with("git push ")
                && (reload_failed || r.is_ok())
                && self.session.preferences.gitlab.enabled
                && self.repo.root == self.gitlab_repo_checked_root
                && matches!(self.gitlab_repo_state, gitlab::GitLabRepoState::Connected { .. })
            {
                // GitLab may create the pipeline asynchronously after accepting the push.
                let now = std::time::Instant::now();
                self.gitlab_push_pipeline_checks = [20, 8, 0]
                    .map(|secs| now + Duration::from_secs(secs))
                    .to_vec();
            }
            self.activity_log.push(ActivityEntry {
                label: label.clone(),
                command,
                detail: log_detail,
                is_error: r.is_err(),
            });
            if self.activity_log.len() > 200 {
                self.activity_log.remove(0);
            }
            if history_only {
                match r {
                    Ok((_, Some(repo))) => {
                        self.replace_repo_preserving_selection(repo);
                        self.last_repo_fingerprint = None;
                        self.bg_sync_rx = None;
                        self.last_sync_check = std::time::Instant::now();
                        self.notice = format!("Showing {} commits", self.repo.commits.len());
                    }
                    Err(error) => {
                        self.notice = error;
                        self.error = true;
                    }
                    Ok((_, None)) => {}
                }
                return true;
            }
            match r {
                Ok((out, repo)) => {
                    self.notice = if out.trim().is_empty() {
                        format!("{label} · Done")
                    } else {
                        out.trim().into()
                    };
                    self.error = false;
                    if let Some(repo) = repo {
                        if self.repo.root != repo.root {
                            self.cancel_amend();
                            self.undo_stack.clear();
                            self.redo_stack.clear();
                            self.toolbar_prompt = None;
                            self.pending_intent_after_add_remote = None;
                            self.file_editor = None;
                            self.solo_branch = None;
                self.pinned_branch = None;
                            self.hidden_branches.clear();
                            self.compare_commit = None;
                            self.merge = None;
                            self.file_history_state = None;
                            self.blame_lines = None;
                            self.file_contents = None;
                            self.binary_file = None;
                            self.file_inspection = None;
                            self.commit_files.clear();
                            self.all_commit_files = None;
                            self.show_all_commit_files = false;
                            self.commit_file_statuses.clear();
                            self.commit_file_stats.clear();
                            self.ai_compose = None;
                            self.summary.clear();
                            self.description.clear();
                            self.graph_cache = None;
                            if matches!(
                                self.editing,
                                Some(
                                    Field::FileEditor
                                        | Field::EditorFind
                                        | Field::EditorReplace
                                        | Field::Merge
                                        | Field::DiffSearch
                                        | Field::CommitSearch
                                        | Field::Summary
                                        | Field::Description
                                        | Field::StashMessage
                                )
                            ) {
                                self.editing = None;
                            }
                        } else if undo_direction == 0 {
                            if let Some((prev_head, prev_branch)) = undo_before {
                                if let Some(after_head) = git::head_sha(&repo.root) {
                                    if after_head != prev_head || repo.branch != prev_branch {
                                        self.undo_stack.push(UndoEntry {
                                            label: label.clone(),
                                            prev_head,
                                            prev_branch,
                                            after_head,
                                            after_branch: repo.branch.clone(),
                                        });
                                        if self.undo_stack.len() > 30 {
                                            self.undo_stack.remove(0);
                                        }
                                        self.redo_stack.clear();
                                    }
                                }
                            }
                        }
                        let prev_files = std::mem::take(&mut self.repo.files);
                        let was_wip_diff = !self.file.is_empty()
                            && self.selected.is_none()
                            && self.selected_stash.is_none()
                            && self.file_history_state.is_none();
                        let remotes_unchanged = self.repo.root == repo.root
                            && self.repo.remotes == repo.remotes;
                        let same_repo_refresh = label == "Refresh" && self.repo.root == repo.root;
                        if same_repo_refresh {
                            self.replace_repo_preserving_selection(repo);
                        } else {
                            self.repo = repo;
                        }
                        self.graph_cache = None;
                        if label == "Refresh" && self.session.preferences.gitlab.enabled {
                            if remotes_unchanged
                                && self.repo.root == self.gitlab_repo_checked_root
                                && matches!(self.gitlab_repo_state, gitlab::GitLabRepoState::Connected { .. })
                            {
                                self.start_gitlab_refresh_toast("Checking the connected project…");
                                self.fetch_gitlab_merge_requests();
                                self.fetch_gitlab_pipelines();
                                self.fetch_gitlab_issues();
                                self.fetch_open_gitlab_pipeline_jobs();
                            } else {
                                self.detect_gitlab_project(true);
                            }
                        }
                        self.last_repo_fingerprint = None;
                        self.bg_sync_rx = None;
                        self.last_sync_check = std::time::Instant::now();
                        if matches!(
                            label.as_str(),
                            "Opening repository" | "Clone repository" | "Initialize repository"
                        ) {
                            if (label != "Opening repository" || self.tab != "Launchpad")
                                && (!self.detached_window || self.active_doc_tab().is_none())
                            {
                                self.tab = "Graph".into();
                            }
                            self.settings = false;
                            if std::mem::take(&mut self.sample_mr_pending) {
                                self.show_sample_mr_tab();
                            }
                        }
                        if matches!(label.as_str(), "Pop stash" | "Apply stash" | "Drop stash") {
                            self.selected_stash = None;
                        }
                        let editor_matches_file = self
                            .file_editor
                            .as_ref()
                            .is_some_and(|e| e.path == self.file);
                        let file_still_in_group = self.repo.files.iter().any(|f| {
                            f.path == self.file
                                && if self.staged_diff {
                                    f.is_staged()
                                } else {
                                    f.is_unstaged()
                                }
                        });
                        if !same_repo_refresh {
                            self.selected = None;
                            self.selected_stash = None;
                        }
                        match refresh_diff_action(
                            &label,
                            same_repo_refresh,
                            was_wip_diff,
                            editor_matches_file,
                            file_still_in_group,
                        ) {
                            RefreshDiffAction::ReloadCurrent => {
                                self.reload_current_diff();
                            }
                            RefreshDiffAction::AdvanceNext => {
                                if let Some(next_path) = next_diff_file_in_group(
                                    &prev_files,
                                    &self.repo.files,
                                    &self.file,
                                    self.staged_diff,
                                    &self.file_filter,
                                    self.reverse_file_order,
                                ) {
                                    let staged = self.staged_diff;
                                    self.select_file(next_path, staged);
                                } else {
                                    self.file.clear();
                                    self.diff.clear();
                                    self.comparison_data = None;
                                }
                            }
                            RefreshDiffAction::Clear => {
                                self.file.clear();
                                self.diff.clear();
                                self.comparison_data = None;
                            }
                        }
                        if !self.session.paths.contains(&self.repo.root) {
                            self.session.paths.push(self.repo.root.clone())
                        }
                        if !self.session.open_tabs.contains(&self.repo.root) {
                            self.session.open_tabs.push(self.repo.root.clone())
                        }
                        self.session.active = self.repo.root.clone();
                        self.save();
                        self.record_action_toast(&label, &cmd_copy, &out);
                        if should_push_now {
                            self.push_current_branch();
                        } else if label == "Add remote"
                            && self.pending_intent_after_add_remote.is_some()
                        {
                            if let Some((branch, intent)) =
                                self.pending_intent_after_add_remote.take()
                            {
                                self.open_set_upstream_prompt(&branch, intent);
                            }
                        } else if self.session.preferences.auto_update_submodules
                            && !self.repo.submodules.is_empty()
                            && matches!(
                                label.as_str(),
                                "Pull"
                                    | "Pull (ff-only)"
                                    | "Pull (rebase)"
                                    | "Checkout"
                                    | "Checkout branch"
                                    | "Checkout remote"
                                    | "Checkout remote branch"
                                    | "Checkout commit"
                                    | "Checkout tag"
                                    | "Merge"
                                    | "Merge branch"
                                    | "Fast-forward"
                                    | "Rebase"
                                    | "Rebase branch"
                                    | "Interactive rebase"
                            )
                        {
                            self.action(
                                "Update submodules",
                                &["submodule", "update", "--init", "--recursive"],
                            );
                        }
                    } else {
                        self.record_action_toast(&label, &cmd_copy, &out);
                    }
                }
                Err(e) => {
                    if label == "Refresh" {
                        self.manual_refresh_toast = false;
                    }
                    let err_title = if reload_failed {
                        "Repository Refresh Failed".to_string()
                    } else if label.starts_with("Push") || label == "Force push (with lease)" {
                        "Push Failed".to_string()
                    } else if label.starts_with("Pull") {
                        "Pull Failed".to_string()
                    } else if label.starts_with("Fetch") {
                        "Fetch Failed".to_string()
                    } else if label.starts_with("Merge") {
                        "Merge Failed".to_string()
                    } else {
                        format!("{label} Failed")
                    };
                    let err_summary: String = if is_commit && !reload_failed {
                        self.commit_failure_output.clone_from(&e);
                        self.dialog("Commit Failed", &e);
                        self.editing = None;
                        "See commit output for details.".into()
                    } else {
                        e.trim()
                            .lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty())
                            .take(2)
                            .collect::<Vec<_>>()
                            .join(" ")
                    };
                    self.show_toast(
                        ToastVariant::Error,
                        err_title,
                        if err_summary.is_empty() {
                            e.clone()
                        } else {
                            err_summary
                        },
                        8_000,
                    );
                    if label == "Opening repository" {
                        self.session.active = self.repo.root.clone();
                        if !self.real() && self.in_repo_view() {
                            self.show_repository_management();
                        }
                    } else if matches!(label.as_str(), "Pop stash" | "Apply stash") {
                        self.dialog("Details", &e);
                    } else if !reload_failed
                        && matches!(
                            label.as_str(),
                            "Push" | "Set upstream & push" | "Force push (with lease)"
                        )
                        && !git::needs_http_auth(&e)
                        && is_non_fast_forward_push_error(&e)
                    {
                        let branch = self.repo.branch.trim().to_string();
                        if !branch.is_empty() && branch != "HEAD" && branch != "Detached HEAD" {
                            let stale_lease = label == "Force push (with lease)"
                                || e.to_ascii_lowercase().contains("stale info");
                            self.toolbar_prompt = Some(ToolbarPrompt::PushRejected {
                                branch,
                                stale_lease,
                            });
                        }
                    }
                    if !reload_failed && !is_commit && git::needs_http_auth(&e) {
                        if let Some(mut ctx) = retry_ctx {
                            if let Some(url) = git::extract_auth_url(&e) {
                                ctx.url_hint = url;
                            }
                            self.pending_auth_retry = Some(ctx);
                            self.dialog = Some(Dialog {
                                kind: "Git Credentials".into(),
                                value: String::new(),
                                extra: String::new(),
                                save_credentials: true,
                                ..Dialog::default()
                            });
                            self.editing = Some(Field::Value);
                            self.cursor = 0;
                            self.selection_anchor = 0;
                        }
                    }
                    self.notice = if is_commit && !reload_failed { "Commit failed".into() } else { e };
                    self.error = true;
                    // A failed merge may still have created conflicts in the worktree.
                    if self.real() && git::is_own_git_repo_root(&self.repo.root) {
                        let limit = self.repo.commits.len().max(git::HISTORY_PAGE_SIZE);
                        if let Ok(repo) = git::load_with_history(&self.repo.root, limit) {
                            if self.repo.root != repo.root {
                                self.cancel_amend();
                            }
                            let operation_started = self.repo.pending_operation.is_none()
                                && repo.pending_operation.is_some();
                            let conflicts_started = !self.repo.has_conflicts() && repo.has_conflicts();
                            self.repo = repo;
                            self.graph_cache = None;
                            self.last_repo_fingerprint = None;
                            self.bg_sync_rx = None;
                            self.last_sync_check = std::time::Instant::now();
                            if operation_started || conflicts_started || self.selected.is_some() {
                                self.working_tree();
                            }
                        }
                    }
                }
            }
            true
        } else {
            changed
        }
    }
    fn dialog(&mut self, kind: &str, value: &str) {
        let value = if kind == "Discard all changes" {
            "Discard all staged, unstaged, and untracked changes in this repository? This cannot be undone."
        } else {
            value
        };
        let auto_focus = matches!(
            kind,
            "Create branch"
                | "Create branch at commit"
                | "Create branch from stash"
                | "Rename branch"
                | "Create tag"
                | "Create tag at commit"
                | "Add remote"
                | "Edit remote URL"
                | "Add worktree"
                | "Add submodule"
                | "Add to .gitignore"
                | "Save stash"
                | "Clone repository"
                | "Merge branch"
                | "Git Credentials"
        );
        let history_target = matches!(
            kind,
            "Reset Hard" | "Reset Mixed" | "Reset Soft" | "Drop commit" | "Discard all changes"
                | "Merge branch" | "Rebase onto branch" | "Cherry-pick commit" | "Revert commit"
                | "Skip commit" | "Abort operation"
        )
            .then(|| (git::current_branch(&self.repo.root).unwrap_or_else(|| "Detached HEAD".into()), git::head_sha(&self.repo.root)));
        let pending_operation = if matches!(kind, "Skip commit" | "Abort operation") {
            self.repo.pending_operation
        } else {
            None
        };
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
            history_target,
            pending_operation,
            ref_snapshot,
            discard_file_snapshot,
            stash_snapshot,
            remote_branch_target,
            repository: Some(self.repo.root.clone()),
            kind: kind.into(),
            value: value.into(),
            ..Dialog::default()
        });
        if auto_focus {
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
        match git::branch_upstream(&self.repo.root, branch) {
            Some((upstream_remote, upstream_branch))
                if upstream_remote == remote && upstream_branch == branch =>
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
        if !self.real() || self.task.is_some() {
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

    pub(crate) fn force_push_branch_overwrite(&mut self, branch: &str) {
        if !self.real() {
            return;
        }
        let branch = branch.trim().to_string();
        if branch.is_empty() || branch == "HEAD" || branch == "Detached HEAD" {
            self.notice = "Switch to a local branch before pushing.".into();
            self.error = true;
            return;
        }
        let (remote, remote_branch) = git::branch_upstream(&self.repo.root, &branch)
            .unwrap_or_else(|| (self.primary_remote(), branch.clone()));
        let refspec = format!("refs/heads/{branch}:refs/heads/{remote_branch}");
        self.action(
            "Force push",
            &["push", "--force", "--set-upstream", "--", &remote, &refspec],
        );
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
            self.diff = git::run(
                &self.repo.root,
                &["show", "--format=fuller", "--stat", &c.id],
            )
            .unwrap_or_default();
            self.commit_files =
                git::commit_paths(&self.repo.root, &c.id, false).unwrap_or_default();
            self.commit_file_statuses =
                git::commit_file_statuses(&self.repo.root, &c.id).unwrap_or_default();
            self.commit_file_stats =
                git::commit_file_numstat(&self.repo.root, &c.id).unwrap_or_default();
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
                self.commit_file_stats =
                    git::diff_file_numstat(&self.repo.root, &base_id, &head_id).unwrap_or_default();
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
                self.selected_stash = Some((stash_ref.to_string(), commit));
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
        self.selected
            .and_then(|index| self.repo.commits.get(index))
            .map(|commit| commit.id.as_str())
    }

    pub(crate) fn open_file_history(&mut self) {
        if self.file_history_state.is_some() {
            self.file_history_state = None;
            self.blame_lines = None;
            self.reload_current_diff();
            return;
        }
        if !self.real() || self.file.is_empty() {
            return;
        }
        let rev = self
            .selected
            .and_then(|index| self.repo.commits.get(index))
            .map(|commit| commit.id.as_str())
            .unwrap_or("HEAD");
        match git::file_history_entries(&self.repo.root, rev, &self.file) {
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
            self.open_file_history();
        }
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
        if self.blame_lines.is_some() {
            self.blame_lines = None;
            return;
        }
        self.file_inspection = None;
        self.refresh_blame_lines();
    }

    fn refresh_blame_lines(&mut self) {
        if !self.real() || self.file.is_empty() {
            return;
        }
        if self.binary_file.is_some() {
            self.blame_lines = Some(Err("Blame is not available for binary files.".into()));
            return;
        }
        let rev = self.active_file_revision().unwrap_or("HEAD").to_string();
        self.blame_lines = Some(git::file_blame_lines(&self.repo.root, &rev, &self.file));
    }

    fn build_binary_file_info(&self, bytes_hint: Option<&[u8]>) -> git::BinaryFileInfo {
        let full_path = std::path::Path::new(&self.repo.root).join(&self.file);
        let is_image = git::is_image_path(&self.file);
        let load_rev_preview = |rev: &str, tag: &str| -> (Option<std::path::PathBuf>, Option<(u32, u32)>, Option<Vec<u8>>) {
            let max_read = if is_image { 20 * 1024 * 1024 } else { 0 };
            if max_read == 0 {
                return (None, None, None);
            }
            if let Some(sz) = git::object_size(&self.repo.root, rev, &self.file) {
                if sz == 0 || sz > max_read {
                    return (None, None, None);
                }
            }
            let Ok(bytes) = git::show_file_bytes(&self.repo.root, rev, &self.file) else {
                return (None, None, None);
            };
            let dims = git::image_dimensions(&bytes);
            let p = git::write_preview_temp(&format!("{tag}_{rev}_{}", self.file), &self.file, &bytes);
            (p, dims, Some(bytes))
        };
        let load_disk_preview = || -> (Option<std::path::PathBuf>, Option<(u32, u32)>, Option<Vec<u8>>) {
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
            let p = git::write_preview_temp(&format!("work_{}", self.file), &self.file, &bytes);
            (p, dims, Some(bytes))
        };

        let mut head_sample: Option<Vec<u8>> = bytes_hint.map(|b| b[..b.len().min(512)].to_vec());
        let (old_size, new_size, old_preview_path, preview_path, old_dims, new_dims) =
            if let Some((_, commit)) = &self.selected_stash {
                let old_rev = format!("{}^1", commit.id);
                let old_s = git::object_size(&self.repo.root, &old_rev, &self.file);
                let new_s = bytes_hint
                    .map(|b| b.len() as u64)
                    .or_else(|| git::object_size(&self.repo.root, &commit.id, &self.file))
                    .or_else(|| {
                        git::object_size(&self.repo.root, &format!("{}^3", commit.id), &self.file)
                    });
                let (old_p, old_d, old_b) = load_rev_preview(&old_rev, "old");
                let (new_p, new_d, new_b) = if is_image {
                    if let Some(b) = bytes_hint {
                        (
                            git::write_preview_temp(&format!("new_stash_{}", self.file), &self.file, b),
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
                let old_rev = if self.file_history_state.is_none() {
                    self.compare_commit
                        .and_then(|ci| self.repo.commits.get(ci))
                        .map(|c| c.id.clone())
                        .unwrap_or_else(|| format!("{rev}^"))
                } else {
                    format!("{rev}^")
                };
                let old_s = git::object_size(&self.repo.root, &old_rev, &self.file);
                let new_s = bytes_hint
                    .map(|b| b.len() as u64)
                    .or_else(|| git::object_size(&self.repo.root, rev, &self.file));
                let (old_p, old_d, old_b) = load_rev_preview(&old_rev, "old");
                let (new_p, new_d, new_b) = if is_image {
                    if let Some(b) = bytes_hint {
                        (
                            git::write_preview_temp(&format!("new_{rev}_{}", self.file), &self.file, b),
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
                let old_s = git::object_size(&self.repo.root, "HEAD", &self.file);
                let new_s = bytes_hint
                    .map(|b| b.len() as u64)
                    .or_else(|| git::object_size(&self.repo.root, "", &self.file));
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
                let old_rev = if git::object_size(&self.repo.root, "", &self.file).is_some() {
                    ""
                } else {
                    "HEAD"
                };
                let old_s = git::object_size(&self.repo.root, old_rev, &self.file);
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
        let kind = git::detect_binary_kind(&self.file, head_sample.as_deref().unwrap_or(&[]));
        git::BinaryFileInfo {
            path: self.file.clone(),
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
        if !self.real() || self.task.is_some() {
            return;
        }
        if path.ends_with('/') {
            match git::ensure_gitkeep_in_empty_dir(&self.repo.root, path) {
                Ok(keep_rel) => {
                    if self.file == path {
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
        if !self.real() || self.task.is_some() {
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
        if !self.real() || self.task.is_some() {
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
        let raw_bytes = if let Some((_, commit)) = &self.selected_stash {
            git::show_file_bytes(&self.repo.root, &commit.id, &self.file)
                .or_else(|_| git::show_file_bytes(&self.repo.root, &format!("{}^3", commit.id), &self.file))
        } else if let Some(rev) = self.active_file_revision() {
            git::show_file_bytes(&self.repo.root, rev, &self.file)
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

    fn select_file(&mut self, path: String, staged: bool) {
        self.comparison_hunk = None;
        self.comparison_data = None;
        self.diff_scroll = ScrollHandle::new();
        self.diff_hscroll = 0.0;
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
        let dir_check =
            std::path::Path::new(&self.repo.root).join(self.file.trim_end_matches('/'));
        if self.file.ends_with('/') || dir_check.is_dir() {
            self.binary_file = None;
            self.comparison_data = None;
            self.comparison_hunk = None;
            self.diff.clear();
            self.whitespace_diff = None;
            return;
        }
        let had_data = self.comparison_data.is_some();
        let prev_scroll = had_data.then(|| self.comparison_list.logical_scroll_top());
        let mut diff = self.load_file_diff(false);
        if self.active_file_revision().is_none()
            && !self.staged_diff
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
        if had_data && self.binary_file.is_none() && !unchanged && new_diff == self.diff {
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
        if self.active_file_revision().is_none()
            && !self.staged_diff
            && res.as_ref().is_ok_and(String::is_empty)
            && !self.diff.is_empty()
        {
            return self.load_untracked_file_diff();
        }
        res
    }
    fn current_action_diff(&self) -> Result<String, String> {
        let mut current = self.load_file_diff(false)?;
        if self.active_file_revision().is_none()
            && !self.staged_diff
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
        if let Some((_, commit)) = &self.selected_stash {
            if self.file_history_state.is_none() {
                return git::stash_file_diff(
                    &self.repo.root,
                    &commit.id,
                    &self.file,
                    context_lines,
                    ignore_whitespace,
                );
            }
        }
        if let (Some(first), Some(second)) = (self.selected, self.compare_commit) {
            if self.file_history_state.is_none()
                && first < self.repo.commits.len()
                && second < self.repo.commits.len()
            {
                let (base_idx, head_idx) = if first > second {
                    (first, second)
                } else {
                    (second, first)
                };
                let base_id = &self.repo.commits[base_idx].id;
                let head_id = &self.repo.commits[head_idx].id;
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
                args.extend(["--end-of-options", base_id.as_str(), head_id.as_str(), "--", &self.file]);
                return git::run(&self.repo.root, &args);
            }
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
        args.extend(["--", &self.file]);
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

    pub(crate) fn load_gitlab_keychain_status(&mut self) {
        let server_url = self.session.preferences.gitlab.server_url.clone();
        if self.gitlab_keychain_checked_url == server_url {
            return;
        }
        self.gitlab_keychain_checked_url = server_url.clone();
        self.gitlab_has_saved_token = matches!(gitlab::load_token_keychain(&server_url), Ok(Some(_)));
    }

    fn clear_gitlab_repo_runtime(&mut self) {
        self.gitlab_bg_rx = None;
        self.gitlab_mrs.clear();
        self.gitlab_mrs_loading = false;
        self.gitlab_mrs_error = None;
        self.gitlab_mrs_bg_rx = None;
        self.gitlab_mr_viewer = None;
        self.gitlab_mr_detail_rx = None;
        self.gitlab_pipelines_by_sha.clear();
        self.gitlab_push_pipeline_checks.clear();
        self.gitlab_pipelines_bg_rx = None;
        self.gitlab_pipeline_viewer = None;
        self.gitlab_pipeline_jobs_rx = None;
        self.gitlab_job_log_rx = None;
        self.gitlab_issues.clear();
        self.gitlab_issues_loading = false;
        self.gitlab_issues_error = None;
        self.gitlab_issues_bg_rx = None;
        self.gitlab_issue_viewer = None;
        self.gitlab_issue_detail_rx = None;
    }

    pub(crate) fn save_gitlab_token(&mut self) {
        let prev_url = self.session.preferences.gitlab.server_url.clone();
        let server_url = match gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url) {
            Ok(url) => url,
            Err(err) => {
                self.gitlab_test_status = Some((false, err.clone()));
                self.notice = err;
                self.error = true;
                return;
            }
        };
        self.session.preferences.gitlab.server_url = server_url.clone();
        let url_changed = !prev_url.eq_ignore_ascii_case(&server_url);
        let token = self.gitlab_token_input.trim().to_string();
        if token.is_empty() {
            let has_existing = matches!(gitlab::load_token_keychain(&server_url), Ok(Some(_)));
            if has_existing {
                self.gitlab_has_saved_token = true;
                self.gitlab_keychain_checked_url = server_url.clone();
                self.session.preferences.gitlab.enabled = true;
                if let Some((tested_url, user, name)) = self.gitlab_last_tested_user.as_ref() {
                    if tested_url.eq_ignore_ascii_case(&server_url) {
                        self.session.preferences.gitlab.connected_username = Some(user.clone());
                        self.session.preferences.gitlab.connected_name = name.clone();
                    } else if url_changed {
                        self.session.preferences.gitlab.connected_username = None;
                        self.session.preferences.gitlab.connected_name = None;
                    }
                } else if url_changed {
                    self.session.preferences.gitlab.connected_username = None;
                    self.session.preferences.gitlab.connected_name = None;
                }
                self.gitlab_cache.clear();
                self.gitlab_browse_loaded = false;
                self.gitlab_browse_projects.clear();
                self.gitlab_test_status = Some((true, "GitLab settings saved".into()));
                self.notice = "GitLab settings saved".into();
                self.error = false;
                self.save();
                self.detect_gitlab_project(true);
                return;
            }
            self.gitlab_test_status = Some((false, "Enter a GitLab Personal Access Token first".into()));
            self.notice = "Enter a GitLab Personal Access Token first".into();
            self.error = true;
            return;
        }
        match gitlab::save_token_keychain(&server_url, &token) {
            Ok(()) => {
                self.gitlab_token_input.clear();
                self.gitlab_has_saved_token = true;
                self.gitlab_keychain_checked_url = server_url.clone();
                self.session.preferences.gitlab.enabled = true;
                if let Some((tested_url, user, name)) = self.gitlab_last_tested_user.as_ref() {
                    if tested_url.eq_ignore_ascii_case(&server_url) {
                        self.session.preferences.gitlab.connected_username = Some(user.clone());
                        self.session.preferences.gitlab.connected_name = name.clone();
                    } else if url_changed {
                        self.session.preferences.gitlab.connected_username = None;
                        self.session.preferences.gitlab.connected_name = None;
                    }
                } else if url_changed {
                    self.session.preferences.gitlab.connected_username = None;
                    self.session.preferences.gitlab.connected_name = None;
                }
                self.gitlab_cache.clear();
                self.gitlab_browse_loaded = false;
                self.gitlab_browse_projects.clear();
                self.gitlab_test_status = Some((
                    true,
                    "Saved GitLab settings (token stored securely in macOS Keychain)".into(),
                ));
                self.notice = "GitLab settings saved".into();
                self.error = false;
                self.save();
                self.detect_gitlab_project(true);
            }
            Err(err) => {
                self.gitlab_test_status = Some((false, err.clone()));
                self.notice = err;
                self.error = true;
            }
        }
    }

    pub(crate) fn clear_gitlab_token(&mut self) {
        let server_url = self.session.preferences.gitlab.server_url.clone();
        let _ = gitlab::delete_token_keychain(&server_url);
        self.gitlab_token_input.clear();
        self.gitlab_has_saved_token = false;
        self.gitlab_keychain_checked_url = server_url;
        self.session.preferences.gitlab.enabled = false;
        self.session.preferences.gitlab.connected_username = None;
        self.session.preferences.gitlab.connected_name = None;
        self.gitlab_last_tested_user = None;
        self.gitlab_test_status = Some((true, "Disconnected from GitLab and removed Keychain token".into()));
        self.gitlab_cache.clear();
        self.gitlab_bg_rx = None;
        self.gitlab_mrs.clear();
        self.gitlab_mrs_loading = false;
        self.gitlab_mrs_error = None;
        self.gitlab_mrs_bg_rx = None;
        self.gitlab_mr_viewer = None;
        self.gitlab_mr_detail_rx = None;
        self.gitlab_pipelines_by_sha.clear();
        self.gitlab_push_pipeline_checks.clear();
        self.gitlab_pipelines_bg_rx = None;
        self.gitlab_pipeline_viewer = None;
        self.gitlab_pipeline_jobs_rx = None;
        self.gitlab_job_log_rx = None;
        self.gitlab_issues.clear();
        self.gitlab_issues_loading = false;
        self.gitlab_issues_error = None;
        self.gitlab_issues_bg_rx = None;
        self.gitlab_issue_viewer = None;
        self.gitlab_issue_detail_rx = None;
        self.gitlab_browse_projects.clear();
        self.gitlab_browse_loading = false;
        self.gitlab_browse_error = None;
        self.gitlab_browse_loaded = false;
        self.gitlab_browse_rx = None;
        self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
        self.notice = "Disconnected from GitLab".into();
        self.error = false;
        self.save();
    }

    pub(crate) fn test_gitlab_connection(&mut self, cx: &mut Context<Self>) {
        if self.gitlab_testing {
            return;
        }
        let server_url = match gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url) {
            Ok(url) => url,
            Err(err) => {
                self.gitlab_test_status = Some((false, err.clone()));
                self.notice = err;
                self.error = true;
                return;
            }
        };
        self.session.preferences.gitlab.server_url = server_url.clone();
        let typed_token = self.gitlab_token_input.trim().to_string();
        let token_was_typed = !typed_token.is_empty();
        let token = if token_was_typed {
            typed_token
        } else {
            match gitlab::load_token_keychain(&server_url) {
                Ok(Some(saved)) => saved,
                Ok(None) => {
                    let msg = "Enter a GitLab Personal Access Token (read_api scope) to test connection".to_string();
                    self.gitlab_test_status = Some((false, msg.clone()));
                    self.notice = msg;
                    self.error = true;
                    return;
                }
                Err(err) => {
                    self.gitlab_test_status = Some((false, err.clone()));
                    self.notice = err;
                    self.error = true;
                    return;
                }
            }
        };

        self.gitlab_testing = true;
        self.gitlab_test_status = None;
        self.notice = format!("Testing read-only connection to {server_url}…");
        self.error = false;
        cx.spawn(async move |app, cx| {
            let url_for_bg = server_url.clone();
            let tok_for_bg = token.clone();
            let res = cx
                .background_executor()
                .spawn(async move { gitlab::fetch_current_user(&url_for_bg, &tok_for_bg) })
                .await;
            let _ = app.update(cx, |app, cx| {
                app.gitlab_testing = false;
                match res {
                    Ok(user) => {
                        let clean_name = if user.name.trim().is_empty() {
                            None
                        } else {
                            Some(user.name.clone())
                        };
                        app.gitlab_last_tested_user = Some((
                            server_url.clone(),
                            user.username.clone(),
                            clean_name.clone(),
                        ));
                        let display = if user.name.trim().is_empty() {
                            format!("@{}", user.username)
                        } else {
                            format!("{} (@{})", user.name, user.username)
                        };
                        if token_was_typed {
                            app.gitlab_test_status = Some((
                                true,
                                format!(
                                    "Test succeeded (read-only) as {display} — click Save to keep it"
                                ),
                            ));
                            app.notice = format!("GitLab test succeeded as @{} (not saved yet)", user.username);
                            app.error = false;
                        } else {
                            app.session.preferences.gitlab.connected_username = Some(user.username.clone());
                            app.session.preferences.gitlab.connected_name = clean_name;
                            app.gitlab_test_status = Some((
                                true,
                                format!("Connected (read-only) as {display}"),
                            ));
                            app.notice = format!("GitLab connected as @{}", user.username);
                            app.error = false;
                        }
                    }
                    Err(err) => {
                        app.gitlab_test_status = Some((false, err.clone()));
                        app.notice = err;
                        app.error = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn open_file_editor(&mut self, path: String) {
        if !self.real() || path.is_empty() {
            return;
        }
        match git::read_working_tree_file(&self.repo.root, &path) {
            Ok((text, eol)) => {
                self.selected = None;
                self.selected_stash = None;
                self.file_history_state = None;
                self.blame_lines = None;
                self.file = path.clone();
                self.binary_file = None;
                let highlights = syntax::highlight_document(&text, &path);
                self.file_editor = Some(FileEditState {
                    repo_root: self.repo.root.clone(),
                    path,
                    original: text.clone(),
                    text,
                    eol,
                    dirty: false,
                    undo_stack: Vec::new(),
                    redo_stack: Vec::new(),
                    preferred_col: None,
                    highlights,
                    find_open: false,
                    replace_open: false,
                    find_query: String::new(),
                    replace_query: String::new(),
                    find_case_sensitive: false,
                    find_matches: Vec::new(),
                    find_current: None,
                });
                self.editor_vscroll.set_offset(gpui::point(px(0.), px(0.)));
                self.editor_hscroll.set_offset(gpui::point(px(0.), px(0.)));
                self.editing = Some(Field::FileEditor);
                self.cursor = 0;
                self.selection_anchor = 0;
                self.editor_reveal_cursor.set(true);
            }
            Err(err) => {
                self.notice = err.clone();
                self.error = true;
                self.show_toast(ToastVariant::Error, "Cannot Edit File", err, 4000);
            }
        }
    }

    pub(crate) fn save_file_editor(&mut self) {
        if !self.real() {
            return;
        }
        let Some(editor) = self.file_editor.as_mut() else {
            return;
        };
        if !editor.repo_root.is_empty() && editor.repo_root != self.repo.root {
            let err = "Active repository changed; reopen the file before saving.".to_string();
            self.notice = err.clone();
            self.error = true;
            self.show_toast(ToastVariant::Error, "Save Blocked", err, 4500);
            return;
        }
        let path = editor.path.clone();
        let text = editor.text.clone();
        let eol = editor.eol;
        match git::save_working_tree_file(&self.repo.root, &path, &text, eol) {
            Ok(()) => {
                editor.original = text;
                editor.dirty = false;
                self.notice = format!("Saved {path}");
                self.error = false;
                self.show_toast(ToastVariant::Success, "File Saved", path, 2500);
                self.action("Refresh", &[]);
            }
            Err(err) => {
                self.notice = err.clone();
                self.error = true;
                self.show_toast(ToastVariant::Error, "Save Failed", err, 4500);
            }
        }
    }

    pub(crate) fn revert_file_editor(&mut self) {
        if let Some(editor) = self.file_editor.as_mut() {
            editor.push_undo(self.cursor);
            editor.text = editor.original.clone();
            editor.dirty = false;
            editor.preferred_col = None;
            editor.refresh_highlights();
            if editor.find_open {
                editor.recompute_matches(0);
            } else {
                editor.find_matches.clear();
                editor.find_current = None;
            }
            if self.editing == Some(Field::FileEditor) {
                self.cursor = 0;
                self.selection_anchor = 0;
            }
            self.editor_reveal_cursor.set(true);
            self.notice = format!("Reverted unsaved edits in {}", editor.path);
            self.error = false;
        }
    }

    pub(crate) fn close_file_editor(&mut self) {
        if let Some(editor) = self.file_editor.take() {
            if matches!(
                self.editing,
                Some(Field::FileEditor | Field::EditorFind | Field::EditorReplace)
            ) {
                self.editing = None;
            }
            let path = editor.path;
            if self.file == path {
                self.select_file(path, self.staged_diff);
            }
        }
    }

    pub(crate) fn open_editor_find(&mut self, show_replace: bool) {
        let prefill = if self.editing == Some(Field::FileEditor) {
            self.file_editor.as_ref().and_then(|ed| {
                let c = ed.text.floor_char_boundary(self.cursor.min(ed.text.len()));
                let a = ed
                    .text
                    .floor_char_boundary(self.selection_anchor.min(ed.text.len()));
                if c != a {
                    let s = &ed.text[c.min(a)..c.max(a)];
                    if !s.contains('\n') && s.len() <= 120 {
                        return Some(s.to_string());
                    }
                }
                None
            })
        } else {
            None
        };
        let near = self.cursor;
        if let Some(editor) = self.file_editor.as_mut() {
            editor.find_open = true;
            if show_replace {
                editor.replace_open = true;
            }
            if let Some(q) = prefill {
                editor.find_query = q;
            }
            editor.recompute_matches(near);
            let qlen = editor.find_query.len();
            self.editing = Some(Field::EditorFind);
            self.selection_anchor = 0;
            self.cursor = qlen;
            self.editor_reveal_cursor.set(true);
        }
    }

    pub(crate) fn close_editor_find(&mut self) {
        if let Some(editor) = self.file_editor.as_mut() {
            editor.find_open = false;
            editor.replace_open = false;
            editor.find_matches.clear();
            editor.find_current = None;
            let cur = self.cursor.min(editor.text.len());
            self.editing = Some(Field::FileEditor);
            self.cursor = editor.text.floor_char_boundary(cur);
            self.selection_anchor = self.cursor;
            self.editor_reveal_cursor.set(true);
        }
    }

    pub(crate) fn jump_editor_match(&mut self, forward: bool) {
        let Some(editor) = self.file_editor.as_mut() else {
            return;
        };
        if editor.find_matches.is_empty() {
            editor.recompute_matches(0);
        }
        let n = editor.find_matches.len();
        if n == 0 {
            return;
        }
        let next_idx = match editor.find_current {
            Some(cur) => {
                if forward {
                    (cur + 1) % n
                } else {
                    (cur + n - 1) % n
                }
            }
            None => 0,
        };
        editor.find_current = Some(next_idx);
        let range = editor.find_matches[next_idx].clone();
        if self.editing == Some(Field::FileEditor) {
            self.selection_anchor = range.start;
            self.cursor = range.end;
        }
        self.editor_reveal_cursor.set(true);
    }

    pub(crate) fn replace_current_editor_match(&mut self) {
        let Some(editor) = self.file_editor.as_mut() else {
            return;
        };
        let Some(cur_idx) = editor.find_current else {
            return;
        };
        let Some(range) = editor.find_matches.get(cur_idx).cloned() else {
            return;
        };
        if range.start > range.end
            || range.end > editor.text.len()
            || !editor.text.is_char_boundary(range.start)
            || !editor.text.is_char_boundary(range.end)
        {
            editor.recompute_matches(0);
            return;
        }
        let replacement = editor.replace_query.clone();
        editor.push_undo(range.start);
        editor.text.replace_range(range.clone(), &replacement);
        editor.dirty = editor.text != editor.original;
        editor.refresh_highlights();
        let after = range.start + replacement.len();
        editor.recompute_matches(after);
        if self.editing == Some(Field::FileEditor) {
            self.cursor = after;
            self.selection_anchor = after;
        }
        self.editor_reveal_cursor.set(true);
    }

    pub(crate) fn replace_all_editor_matches(&mut self) {
        let Some(editor) = self.file_editor.as_mut() else {
            return;
        };
        if editor.find_query.is_empty() {
            return;
        }
        editor.recompute_matches(0);
        let count = editor.find_matches.len();
        if count == 0 {
            self.notice = "No matches to replace".into();
            self.error = false;
            return;
        }
        let safe_cur = editor.text.floor_char_boundary(self.cursor.min(editor.text.len()));
        editor.push_undo(safe_cur);
        let replacement = editor.replace_query.clone();
        let mut new_text = String::with_capacity(editor.text.len());
        let mut last = 0usize;
        let mut replaced = 0usize;
        for r in &editor.find_matches {
            if r.start < last
                || r.start > r.end
                || r.end > editor.text.len()
                || !editor.text.is_char_boundary(r.start)
                || !editor.text.is_char_boundary(r.end)
            {
                continue;
            }
            new_text.push_str(&editor.text[last..r.start]);
            new_text.push_str(&replacement);
            last = r.end;
            replaced += 1;
        }
        new_text.push_str(&editor.text[last..]);
        editor.text = new_text;
        editor.dirty = editor.text != editor.original;
        editor.refresh_highlights();
        editor.recompute_matches(0);
        if self.editing == Some(Field::FileEditor) {
            let clamped_cur = editor
                .text
                .floor_char_boundary(self.cursor.min(editor.text.len()));
            self.cursor = clamped_cur;
            self.selection_anchor = clamped_cur;
        }
        self.editor_reveal_cursor.set(true);
        let msg = format!(
            "Replaced {replaced} occurrence{}",
            if replaced == 1 { "" } else { "s" }
        );
        self.notice = msg.clone();
        self.error = false;
        self.show_toast(ToastVariant::Success, "Replace All", msg, 2500);
    }

    pub(crate) fn has_associated_gitlab_repo(&self) -> bool {
        matches!(
            self.gitlab_repo_state,
            gitlab::GitLabRepoState::Detecting(_)
                | gitlab::GitLabRepoState::Connected { .. }
                | gitlab::GitLabRepoState::Error { .. }
        ) || !self.gitlab_pipelines_by_sha.is_empty()
    }

    pub(crate) fn detect_gitlab_project(&mut self, force_refresh: bool) {
        if !self.real() {
            self.gitlab_repo_checked_root.clear();
            self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
            self.clear_gitlab_repo_runtime();
            return;
        }
        self.gitlab_repo_checked_root = self.repo.root.clone();
        if !self.session.preferences.gitlab.enabled {
            self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
            self.clear_gitlab_repo_runtime();
            return;
        }
        let server_url = match gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url) {
            Ok(url) => url,
            Err(_) => {
                self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
                self.clear_gitlab_repo_runtime();
                return;
            }
        };
        let mut remotes = gitlab::parse_git_remote_v_lines(&self.repo.remotes);
        if remotes.is_empty() {
            remotes = self
                .repo
                .remotes
                .iter()
                .filter_map(|r| r.split_whitespace().next())
                .map(|name| (name.to_string(), git::remote_url(&self.repo.root, name)))
                .filter(|(_, url)| !url.trim().is_empty())
                .collect();
        }
        let Some(matched) = gitlab::detect_matching_remote(&remotes, &server_url) else {
            self.gitlab_repo_state = gitlab::GitLabRepoState::NoMatchingRemote;
            self.clear_gitlab_repo_runtime();
            return;
        };

        if !force_refresh {
            if let Some(cached) =
                self.gitlab_cache
                    .get(&server_url, &matched.project_path, gitlab::PROJECT_CACHE_TTL)
            {
                self.clear_gitlab_repo_runtime();
                self.gitlab_repo_state = gitlab::GitLabRepoState::Connected {
                    remote: matched,
                    project: cached,
                };
                self.fetch_gitlab_merge_requests();
                self.fetch_gitlab_pipelines();
                self.fetch_gitlab_issues();
                return;
            }
        }

        let token = match gitlab::load_token_keychain(&server_url) {
            Ok(Some(tok)) => {
                self.gitlab_has_saved_token = true;
                self.gitlab_keychain_checked_url = server_url.clone();
                tok
            }
            Ok(None) => {
                self.gitlab_has_saved_token = false;
                self.gitlab_repo_state = gitlab::GitLabRepoState::NotConfigured;
                self.clear_gitlab_repo_runtime();
                return;
            }
            Err(err) => {
                self.clear_gitlab_repo_runtime();
                self.gitlab_repo_state = gitlab::GitLabRepoState::Error {
                    remote: matched,
                    message: err,
                };
                return;
            }
        };

        let root = self.repo.root.clone();
        let remote_for_bg = matched.clone();
        let path_for_status = matched.project_path.clone();
        self.clear_gitlab_repo_runtime();
        self.gitlab_repo_state = gitlab::GitLabRepoState::Detecting(matched);
        if force_refresh {
            self.notice = format!("Refreshing GitLab project {path_for_status}…");
            self.error = false;
            self.start_gitlab_refresh_toast(format!("Checking {path_for_status}…"));
        }
        let (tx, rx) = mpsc::channel();
        self.gitlab_bg_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_project(&server_url, &token, &remote_for_bg.project_path);
            let _ = tx.send((root, remote_for_bg, res));
        });
    }

    pub(crate) fn fetch_gitlab_merge_requests(&mut self) {
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            return;
        };
        let root = self.repo.root.clone();
        self.gitlab_last_mr_poll = std::time::Instant::now();
        self.gitlab_mrs_loading = true;
        self.gitlab_mrs_error = None;
        let (tx, rx) = mpsc::channel();
        self.gitlab_mrs_bg_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_merge_requests(&server_url, &token, project_id);
            let _ = tx.send((root, res));
        });
    }

    pub(crate) fn activate_doc_tab(&mut self, tab: DocTab) {
        self.settings = false;
        self.editing = None;
        self.hovered_tab = None;
        self.tab = tab.key().into();
    }

    pub(crate) fn doc_tab_is_open(&self, tab: DocTab) -> bool {
        match tab {
            DocTab::GitLabMr => self.gitlab_mr_viewer.is_some(),
            DocTab::GitLabPipeline => self.gitlab_pipeline_viewer.is_some(),
            DocTab::GitLabIssue => self.gitlab_issue_viewer.is_some(),
            DocTab::AiResult => self.ai_result_tab.is_some(),
        }
    }

    fn ordered_tabs(&self) -> Vec<WorkspaceTab> {
        let mut tabs: Vec<_> = self
            .tab_order
            .iter()
            .filter(|tab| match tab {
                WorkspaceTab::Repo(path) => self.session.open_tabs.contains(path),
                WorkspaceTab::Document(doc) => self.doc_tab_is_open(*doc),
            })
            .cloned()
            .collect();
        for path in self.session.open_tabs.iter().filter(|path| !path.is_empty()) {
            let tab = WorkspaceTab::Repo(path.clone());
            if !tabs.contains(&tab) {
                let index = tabs
                    .iter()
                    .rposition(|tab| matches!(tab, WorkspaceTab::Repo(_)))
                    .map_or(0, |index| index + 1);
                tabs.insert(index, tab);
            }
        }
        for doc in DocTab::ALL {
            let tab = WorkspaceTab::Document(doc);
            if self.doc_tab_is_open(doc) && !tabs.contains(&tab) {
                tabs.push(tab);
            }
        }
        tabs
    }

    fn reorder_tabs(&mut self, source: &WorkspaceTab, slot: usize) {
        let mut tabs = self.ordered_tabs();
        let Some(from) = tabs.iter().position(|tab| tab == source) else {
            return;
        };
        let to = slot.min(tabs.len());
        let to = to - usize::from(from < to);
        if from == to {
            return;
        }
        let moved = tabs.remove(from);
        tabs.insert(to, moved);
        self.save_tab_order(tabs);
    }

    fn place_transferred_tab(&mut self, tab: WorkspaceTab, index: usize) {
        let mut tabs = self.ordered_tabs();
        tabs.retain(|existing| existing != &tab);
        tabs.insert(index.min(tabs.len()), tab);
        self.save_tab_order(tabs);
    }

    fn save_tab_order(&mut self, tabs: Vec<WorkspaceTab>) {
        self.session.open_tabs = tabs
            .iter()
            .filter_map(|tab| match tab {
                WorkspaceTab::Repo(path) => Some(path.clone()),
                WorkspaceTab::Document(_) => None,
            })
            .collect();
        self.tab_order = tabs;
        self.save();
    }

    fn incoming_tab_position(
        window: &gpui::Window,
        tab_bar_height: f32,
    ) -> Option<gpui::Point<gpui::Pixels>> {
        window.pointer_over_window().filter(|position| {
            position.x >= px(0.)
                && position.x < window.viewport_size().width
                && position.y >= px(0.)
                && position.y < px(tab_bar_height)
        })
    }

    fn drop_tab_outside_bar(
        &mut self,
        tab: WorkspaceTab,
        detach_if_missed: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let target = cx.windows().into_iter().find_map(|handle| {
            if handle == window.window_handle() {
                return None;
            }
            let handle = handle.downcast::<App>()?;
            let index = handle.update(cx, |app, window, _| {
                let position = Self::incoming_tab_position(
                    window,
                    app.session.preferences.ui_metrics.tab_bar_h,
                )?;
                Some(
                    app.tab_midpoints
                        .borrow()
                        .iter()
                        .filter(|(existing, midpoint)| existing != &tab && *midpoint <= position.x)
                        .count(),
                )
            }).ok()??;
            Some((handle, index))
        });
        if target.is_some() || detach_if_missed {
            self.move_tab_to_window(tab, window, cx, target);
        }
    }

    fn move_tab_to_window(
        &mut self,
        tab: WorkspaceTab,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
        target: Option<(gpui::WindowHandle<App>, usize)>,
    ) {
        let path = match &tab {
            WorkspaceTab::Repo(path) if self.session.open_tabs.contains(path) => {
                if self.task.is_some() {
                    self.show_toast(
                        ToastVariant::Info,
                        "Repository is busy",
                        "Wait for the current operation to finish before moving its tab.",
                        3500,
                    );
                    cx.notify();
                    return;
                }
                if !git::is_own_git_repo_root(path) {
                    self.notice = "The repository is no longer available.".into();
                    self.error = true;
                    cx.notify();
                    return;
                }
                path.clone()
            }
            WorkspaceTab::Document(doc) if self.doc_tab_is_open(*doc) => self.repo.root.clone(),
            _ => return,
        };
        let handle = if let Some((target, index)) = target {
            let accepted = target.update(cx, |app, target_window, cx| {
                match &tab {
                    WorkspaceTab::Repo(path) => {
                        if app.task.is_some() && app.repo.root != *path {
                            return false;
                        }
                        app.place_transferred_tab(tab.clone(), index);
                        app.settings = false;
                        if app.repo.root == *path {
                            app.tab = "Graph".into();
                        } else {
                            app.open(path.clone());
                        }
                    }
                    WorkspaceTab::Document(doc) => {
                        if app.doc_tab_is_open(*doc)
                            || (*doc != DocTab::AiResult && app.repo.root != path)
                        {
                            return false;
                        }
                    }
                }
                target_window.activate_window();
                cx.notify();
                true
            }).unwrap_or(false);
            if !accepted {
                self.show_toast(
                    ToastVariant::Info,
                    "Tab kept in this window",
                    "The destination is busy or cannot accept this tab.",
                    3500,
                );
                cx.notify();
                return;
            }
            target
        } else {
            let mut session = self.session.clone();
            session.active = path.clone();
            session.open_tabs = if path.is_empty() { Vec::new() } else { vec![path] };
            let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
            session.window_bounds = None;
            match open_workspace_window(
                cx,
                session,
                WindowBounds::Windowed(bounds),
                true,
                None,
                None,
                false,
            ) {
                Ok(handle) => handle,
                Err(error) => {
                    self.notice = format!("Could not move tab to a new window: {error}");
                    self.error = true;
                    cx.notify();
                    return;
                }
            }
        };
        match tab {
            WorkspaceTab::Repo(path) => {
                self.close_repo_tab(&path, window, cx);
                self.closed_tabs.retain(|closed| closed != &path);
                if self.session.active == path {
                    self.session.active = self.session.open_tabs.first().cloned().unwrap_or_default();
                    self.save();
                }
            }
            WorkspaceTab::Document(doc) => {
                let open = self.open_doc_tabs();
                let _ = handle.update(cx, |app, _, cx| {
                    app.gitlab_repo_state = self.gitlab_repo_state.clone();
                    app.gitlab_repo_checked_root = self.gitlab_repo_checked_root.clone();
                    match doc {
                        DocTab::GitLabMr => {
                            app.gitlab_mr_viewer = self.gitlab_mr_viewer.take();
                            app.gitlab_mr_detail_rx = self.gitlab_mr_detail_rx.take();
                        }
                        DocTab::GitLabPipeline => {
                            app.gitlab_pipeline_viewer = self.gitlab_pipeline_viewer.take();
                            app.gitlab_pipeline_jobs_rx = self.gitlab_pipeline_jobs_rx.take();
                            app.gitlab_job_log_rx = self.gitlab_job_log_rx.take();
                        }
                        DocTab::GitLabIssue => {
                            app.gitlab_issue_viewer = self.gitlab_issue_viewer.take();
                            app.gitlab_issue_detail_rx = self.gitlab_issue_detail_rx.take();
                        }
                        DocTab::AiResult => app.ai_result_tab = self.ai_result_tab.take(),
                    }
                    if let Some((_, index)) = target {
                        app.place_transferred_tab(WorkspaceTab::Document(doc), index);
                    }
                    app.activate_doc_tab(doc);
                    cx.notify();
                });
                self.finish_closing_doc_tab(doc, open, window, cx);
            }
        }
        window.refresh();
        cx.notify();
    }

    pub(crate) fn open_doc_tabs(&self) -> Vec<DocTab> {
        self.ordered_tabs()
            .into_iter()
            .filter_map(|tab| match tab {
                WorkspaceTab::Document(doc) => Some(doc),
                WorkspaceTab::Repo(_) => None,
            })
            .collect()
    }

    /// The document tab currently shown in the main area, if any.
    pub(crate) fn active_doc_tab(&self) -> Option<DocTab> {
        if self.settings {
            return None;
        }
        DocTab::from_key(&self.tab).filter(|t| self.doc_tab_is_open(*t))
    }

    /// True while the repository graph view (not Launchpad, Repository Management,
    /// Preferences or a document tab) is showing.
    pub(crate) fn in_repo_view(&self) -> bool {
        self.tab != "Repository Management"
            && self.tab != "Launchpad"
            && DocTab::from_key(&self.tab)
                .filter(|t| self.doc_tab_is_open(*t))
                .is_none()
    }

    pub(crate) fn doc_tab_title(&self, tab: DocTab) -> String {
        match tab {
            DocTab::GitLabMr => self
                .gitlab_mr_viewer
                .as_ref()
                .map(|v| format!("!{} {}", v.mr.iid, v.mr.title))
                .unwrap_or_default(),
            DocTab::GitLabPipeline => self
                .gitlab_pipeline_viewer
                .as_ref()
                .map(|v| format!("Pipeline #{}", v.pipeline.id))
                .unwrap_or_default(),
            DocTab::GitLabIssue => self
                .gitlab_issue_viewer
                .as_ref()
                .map(|v| format!("#{} {}", v.issue.iid, v.issue.title))
                .unwrap_or_default(),
            DocTab::AiResult => self
                .ai_result_tab
                .as_ref()
                .map(|r| r.title.clone())
                .unwrap_or_default(),
        }
    }

    pub(crate) fn close_doc_tab(&mut self, tab: DocTab, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let open = self.open_doc_tabs();
        match tab {
            DocTab::GitLabMr => {
                self.gitlab_mr_viewer = None;
                self.gitlab_mr_detail_rx = None;
            }
            DocTab::GitLabPipeline => {
                self.gitlab_pipeline_viewer = None;
                self.gitlab_pipeline_jobs_rx = None;
                self.gitlab_job_log_rx = None;
            }
            DocTab::GitLabIssue => {
                self.gitlab_issue_viewer = None;
                self.gitlab_issue_detail_rx = None;
            }
            DocTab::AiResult => self.ai_result_tab = None,
        }
        self.finish_closing_doc_tab(tab, open, window, cx);
    }

    fn finish_closing_doc_tab(
        &mut self,
        tab: DocTab,
        open: Vec<DocTab>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let pos = open.iter().position(|t| *t == tab);
        self.tab_order.retain(|entry| *entry != WorkspaceTab::Document(tab));
        if self.tab == tab.key() {
            let remaining: Vec<DocTab> = open.into_iter().filter(|t| *t != tab).collect();
            let next = pos.and_then(|p| {
                remaining
                    .get(p.min(remaining.len().saturating_sub(1)))
                    .copied()
            });
            self.tab = match next {
                Some(next) => next.key().into(),
                None if self.real() => "Graph".into(),
                None => "Repository Management".into(),
            };
        }
        if pos.is_some() {
            self.close_window_if_empty(window, cx);
        }
    }

    /// Fills the merge request tab with local sample data (used only by
    /// `--screenshot-sample-mr`, never contacts a server).
    fn show_sample_mr_tab(&mut self) {
        let Ok(mr) = serde_json::from_value::<gitlab::GitLabMergeRequest>(serde_json::json!({
            "iid": 42,
            "title": "Add offline mode to the sync service",
            "description": "## Summary\n\nLets the sync service queue changes while offline and replay them later.\n\n- Adds a local queue\n- Retries with backoff",
            "state": "opened",
            "source_branch": "feature/offline-sync",
            "target_branch": "main",
            "author": { "name": "Sample Author", "username": "sample" },
            "labels": ["feature", "sync"],
            "detailed_merge_status": "mergeable"
        })) else {
            return;
        };
        let sample_mr = mr.clone();
        let sonar_discussion = gitlab::GitLabDiscussion {
            id: "sonar-1".into(),
            individual_note: true,
            notes: vec![gitlab::GitLabDiscussionNote {
                id: 99,
                body: "<!-- sonar -->\r\n[![Quality Gate Passed](https://sonar.example.com/badge.png 'Quality Gate Passed')](https://sonar.example.com/dash)\r\n\r\n![](https://sonar.example.com/ok.png) [0 New issues](https://sonar.example.com/issues)\r\n\r\n| Metric | Value |\r\n| --- | --- |\r\n| Coverage | ![](https://sonar.example.com/cov.png) 94.2%<br/>on new code |\r\n".into(),
                author: gitlab::GitLabAuthor {
                    username: "sonarqube".into(),
                    name: "SonarQube Bot".into(),
                },
                created_at: "2026-12-01T09:05:00Z".into(),
                system: false,
                resolvable: false,
                resolved: None,
                position: Some(gitlab::GitLabDiscussionPosition {
                    old_path: Some("src/workspace/diff.rs".into()),
                    new_path: Some("src/workspace/diff.rs".into()),
                    old_line: None,
                    new_line: Some(150),
                }),
            }],
        };
        let mut discussions = gitlab::sample_mr_discussions(142);
        discussions.push(sonar_discussion);
        let sample_changes = vec![gitlab::GitLabMrChange {
            old_path: "src/workspace/diff.rs".into(),
            new_path: "src/workspace/diff.rs".into(),
            new_file: false,
            renamed_file: false,
            deleted_file: false,
            diff: "@@ -145,6 +145,8 @@ fn stage_hunk(hunks: &[Hunk]) {\n     let mut out = Vec::new();\n-    for hunk in hunks {\n-        out.push(hunk.patch());\n+    if hunks.is_empty() {\n+        return;\n+    }\n+    for hunk in hunks {\n+        out.push(hunk.patch_cached());\n     }\n }\n".into(),
        }];
        self.gitlab_mr_viewer = Some(GitLabMrViewerState {
            project_id: 101,
            mr: sample_mr.clone(),
            loading: false,
            detail: Some(gitlab::GitLabMrDetail {
                mr: sample_mr,
                notes: Vec::new(),
                notes_complete: true,
                discussions,
            }),
            error: None,
            active_tab: "Changes",
            changes: Some(sample_changes),
            changes_error: None,
            changes_rx: None,
        });
        self.activate_doc_tab(DocTab::GitLabMr);
    }

    pub(crate) fn open_ai_result_tab(&mut self, title: &str, text: &str) {
        self.ai_result_tab = Some(AiResultTab {
            title: title.to_string(),
            text: text.to_string(),
        });
        self.activate_doc_tab(DocTab::AiResult);
    }

    pub(crate) fn open_gitlab_mr(&mut self, mr: gitlab::GitLabMergeRequest) {
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        self.open_gitlab_mr_in_project(project_id, mr);
    }

    pub(crate) fn open_gitlab_mr_in_project(
        &mut self,
        project_id: u64,
        mr: gitlab::GitLabMergeRequest,
    ) {
        let iid = mr.iid;
        self.activate_doc_tab(DocTab::GitLabMr);
        self.gitlab_mr_viewer = Some(GitLabMrViewerState {
            project_id,
            mr,
            loading: true,
            detail: None,
            error: None,
            active_tab: "Overview",
            changes: None,
            changes_error: None,
            changes_rx: None,
        });
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            if let Some(v) = self.gitlab_mr_viewer.as_mut() {
                v.loading = false;
                v.error = Some("Invalid GitLab server URL".into());
            }
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            if let Some(v) = self.gitlab_mr_viewer.as_mut() {
                v.loading = false;
                v.error = Some("No GitLab token saved in Keychain".into());
            }
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_mr_detail_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_merge_request_detail(&server_url, &token, project_id, iid);
            let _ = tx.send((project_id, iid, res));
        });
    }

    pub(crate) fn show_gitlab_mr_changes(&mut self) {
        let Some(viewer) = self.gitlab_mr_viewer.as_mut() else {
            return;
        };
        let project_id = viewer.project_id;
        if project_id == 0 {
            return;
        }
        viewer.active_tab = "Changes";
        if viewer.changes.is_some() || viewer.changes_rx.is_some() {
            return;
        }

        viewer.changes_error = None;
        let credentials = gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
            .and_then(|server_url| {
                let token = gitlab::load_token_keychain(&server_url)?
                    .ok_or_else(|| "No GitLab token saved in Keychain".to_string())?;
                Ok((server_url, token))
            });
        let (server_url, token) = match credentials {
            Ok(credentials) => credentials,
            Err(error) => {
                viewer.changes_error = Some(error);
                return;
            }
        };
        let iid = viewer.mr.iid;
        let (tx, rx) = mpsc::channel();
        viewer.changes_rx = Some(rx);
        std::thread::spawn(move || {
            let result = gitlab::fetch_merge_request_changes(&server_url, &token, project_id, iid);
            let _ = tx.send(result);
        });
    }

    pub(crate) fn fetch_gitlab_pipelines(&mut self) {
        if self.gitlab_pipelines_bg_rx.is_some() {
            return;
        }
        self.gitlab_last_pipeline_poll = std::time::Instant::now();
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            return;
        };
        let updated_after = self
            .gitlab_pipelines_by_sha
            .values()
            .flatten()
            .map(|pipeline| pipeline.updated_at.as_str())
            .filter(|timestamp| !timestamp.is_empty())
            .max()
            .map(str::to_owned);
        let root = self.repo.root.clone();
        let (tx, rx) = mpsc::channel();
        self.gitlab_pipelines_bg_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_pipelines(&server_url, &token, project_id, updated_after.as_deref());
            let _ = tx.send((root, res));
        });
    }

    pub(crate) fn open_gitlab_pipeline(&mut self, pipeline: gitlab::GitLabPipeline) {
        if !matches!(self.gitlab_repo_state, gitlab::GitLabRepoState::Connected { .. }) {
            return;
        }
        self.gitlab_pipeline_jobs_rx = None;
        self.gitlab_job_log_rx = None;
        self.activate_doc_tab(DocTab::GitLabPipeline);
        self.gitlab_pipeline_viewer = Some(GitLabPipelineViewerState {
            pipeline,
            loading_jobs: true,
            final_jobs_loaded: false,
            jobs: Vec::new(),
            jobs_error: None,
            selected_job: None,
            loading_log: false,
            log_text: None,
            log_error: None,
        });
        self.fetch_open_gitlab_pipeline_jobs();
    }

    fn fetch_open_gitlab_pipeline_jobs(&mut self) {
        if self.gitlab_pipeline_jobs_rx.is_some() {
            return;
        }
        let Some(viewer) = self.gitlab_pipeline_viewer.as_ref() else {
            return;
        };
        if viewer.final_jobs_loaded {
            return;
        }
        let gitlab::GitLabRepoState::Connected { project, .. } = &self.gitlab_repo_state else {
            return;
        };
        let project_id = project.id;
        let pipeline_id = viewer.pipeline.id;
        // A request started before completion may still return an in-progress snapshot.
        let pipeline_was_finished = gitlab::ci_status_is_finished(&viewer.pipeline.status);
        self.gitlab_last_jobs_poll = std::time::Instant::now();
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
                v.loading_jobs = false;
                v.jobs_error = Some("Invalid GitLab server URL".into());
            }
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
                v.loading_jobs = false;
                v.jobs_error = Some("No GitLab token saved in Keychain".into());
            }
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_pipeline_jobs_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_pipeline_jobs(&server_url, &token, project_id, pipeline_id);
            let _ = tx.send((project_id, pipeline_id, pipeline_was_finished, res));
        });
    }

    pub(crate) fn select_gitlab_job(&mut self, job: gitlab::GitLabJob) {
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        let job_id = job.id;
        if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
            v.selected_job = Some(job);
            v.loading_log = true;
            v.log_text = None;
            v.log_error = None;
        } else {
            return;
        }
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
                v.loading_log = false;
                v.log_error = Some("Invalid GitLab server URL".into());
            }
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            if let Some(v) = self.gitlab_pipeline_viewer.as_mut() {
                v.loading_log = false;
                v.log_error = Some("No GitLab token saved in Keychain".into());
            }
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_job_log_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_job_trace(&server_url, &token, project_id, job_id);
            let _ = tx.send((project_id, job_id, res));
        });
    }

    pub(crate) fn fetch_gitlab_issues(&mut self) {
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            return;
        };
        let state = if self.gitlab_issues_filter == "Closed" {
            "closed"
        } else {
            "opened"
        };
        let root = self.repo.root.clone();
        self.gitlab_last_issue_poll = std::time::Instant::now();
        self.gitlab_issues_loading = true;
        self.gitlab_issues_error = None;
        let (tx, rx) = mpsc::channel();
        self.gitlab_issues_bg_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_issues(&server_url, &token, project_id, state);
            let _ = tx.send((root, state, res));
        });
    }

    pub(crate) fn open_gitlab_issue(&mut self, issue: gitlab::GitLabIssue) {
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        self.open_gitlab_issue_in_project(project_id, issue);
    }

    pub(crate) fn open_gitlab_issue_in_project(
        &mut self,
        project_id: u64,
        issue: gitlab::GitLabIssue,
    ) {
        let iid = issue.iid;
        self.activate_doc_tab(DocTab::GitLabIssue);
        self.gitlab_issue_viewer = Some(GitLabIssueViewerState {
            project_id,
            issue,
            loading: true,
            detail: None,
            error: None,
        });
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            if let Some(v) = self.gitlab_issue_viewer.as_mut() {
                v.loading = false;
                v.error = Some("Invalid GitLab server URL".into());
            }
            return;
        };
        let Ok(Some(token)) = gitlab::load_token_keychain(&server_url) else {
            if let Some(v) = self.gitlab_issue_viewer.as_mut() {
                v.loading = false;
                v.error = Some("No GitLab token saved in Keychain".into());
            }
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.gitlab_issue_detail_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_issue_detail(&server_url, &token, project_id, iid);
            let _ = tx.send((project_id, iid, res));
        });
    }

    pub(crate) fn fetch_gitlab_browse_projects(&mut self) {
        let Ok(server_url) =
            gitlab::normalize_server_url(&self.session.preferences.gitlab.server_url)
        else {
            self.gitlab_browse_error = Some("Invalid GitLab server URL".into());
            return;
        };
        let token = match gitlab::load_token_keychain(&server_url) {
            Ok(Some(tok)) => {
                self.gitlab_has_saved_token = true;
                self.gitlab_keychain_checked_url = server_url.clone();
                tok
            }
            Ok(None) => {
                self.gitlab_has_saved_token = false;
                self.gitlab_browse_error = Some(
                    "Connect your GitLab account in Preferences → Integrations first.".into(),
                );
                return;
            }
            Err(err) => {
                self.gitlab_browse_error = Some(err);
                return;
            }
        };
        let search = self.repo_search.trim().to_string();
        self.gitlab_browse_loading = true;
        self.gitlab_browse_error = None;
        let (tx, rx) = mpsc::channel();
        self.gitlab_browse_rx = Some(rx);
        std::thread::spawn(move || {
            let res = gitlab::fetch_accessible_projects(&server_url, &token, &search);
            let _ = tx.send(res);
        });
    }

    pub(crate) fn fetch_ai_models(&mut self, cx: &mut Context<Self>) {
        if self.ai_fetching_models {
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let provider = cfg.provider;
        let provider_label = provider.label();
        self.ai_fetching_models = true;
        self.notice = format!("Fetching available models from {provider_label}…");
        self.error = false;
        cx.spawn(async move |app, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { ai::fetch_available_models(&cfg) })
                .await;
            let _ = app.update(cx, |app, cx| {
                app.ai_fetching_models = false;
                match res {
                    Ok(models) => {
                        if app.session.preferences.ai.provider == provider {
                            let count = models.len();
                            if app.session.preferences.ai.model.trim().is_empty() {
                                if let Some(first) = models.first() {
                                    app.session.preferences.ai.model = first.clone();
                                    app.save();
                                }
                            }
                            app.ai_fetched_models = models;
                            app.notice =
                                format!("Loaded {count} available models from {provider_label}");
                            app.error = false;
                        }
                    }
                    Err(err) => {
                        app.notice = err;
                        app.error = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn test_ai_connection(&mut self, cx: &mut Context<Self>) {
        if self.ai_busy {
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let root = self.real().then(|| self.repo.root.clone());
        let provider_label = cfg.provider.label();
        self.ai_busy = true;
        self.notice = format!("Testing {provider_label}…");
        self.error = false;
        cx.spawn(async move |app, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { ai::call_ai(&cfg, "Reply with OK.", root.as_deref()) })
                .await;
            let _ = app.update(cx, |app, cx| {
                app.ai_busy = false;
                match res {
                    Ok(reply) => {
                        let snippet: String = reply.trim().chars().take(60).collect();
                        app.notice = format!("{provider_label} connected ({snippet})");
                        app.error = false;
                    }
                    Err(err) => {
                        app.notice = err;
                        app.error = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_ai_generation(&mut self, title: &str) {
        self.ai_busy = true;
        self.notice = format!("{title} · {}", ai::PROCESSING_STATUS);
        self.error = false;
        self.ai_generation_toast = Some(self.push_toast(
            ToastVariant::Loading,
            title,
            ai::PROCESSING_STATUS,
            0,
        ));
    }

    fn update_ai_generation_status(&mut self, status: &str) {
        let Some(id) = self.ai_generation_toast else {
            return;
        };
        if let Some(toast) = self.toasts.iter_mut().find(|t| t.id == id) {
            if toast.content != status {
                toast.content = status.into();
                self.notice = format!("{} · {status}", toast.title);
            }
        }
    }

    fn finish_ai_generation(&mut self, title: &str, error: Option<String>) {
        self.ai_busy = false;
        if let Some(id) = self.ai_generation_toast.take() {
            self.toasts.retain(|toast| toast.id != id);
        }
        self.error = error.is_some();
        self.notice = error.unwrap_or_else(|| title.into());
        if self.error {
            let detail = self
                .notice
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("");
            self.push_toast(ToastVariant::Error, title, detail.to_string(), 8_000);
        } else {
            self.push_toast(ToastVariant::Success, title, "Done", 4_000);
        }
    }

    fn spawn_ai_with_status<T: Send + 'static>(
        &mut self,
        title: &str,
        work: impl FnOnce(ai::StatusReporter) -> Result<T, String> + Send + 'static,
        on_done: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.start_ai_generation(title);
        cx.notify();
        let origin_root = self.repo.root.clone();
        let (status_tx, status_rx) = mpsc::channel::<String>();
        let (result_tx, result_rx) = mpsc::channel::<Result<T, String>>();
        let reporter: ai::StatusReporter = std::sync::Arc::new(move |phase| {
            let _ = status_tx.send(phase);
        });
        std::thread::spawn(move || {
            let res = work(reporter);
            let _ = result_tx.send(res);
        });
        cx.spawn(async move |app, cx| {
            loop {
                let mut latest_status: Option<String> = None;
                while let Ok(phase) = status_rx.try_recv() {
                    latest_status = Some(phase);
                }
                if let Some(phase) = latest_status {
                    let _ = app.update(cx, |app, cx| {
                        app.update_ai_generation_status(&phase);
                        cx.notify();
                    });
                }
                match result_rx.try_recv() {
                    Ok(res) => {
                        let _ = app.update(cx, |app, cx| {
                            if !origin_root.is_empty() && app.repo.root != origin_root {
                                app.ai_busy = false;
                                if let Some(id) = app.ai_generation_toast.take() {
                                    app.toasts.retain(|t| t.id != id);
                                }
                            } else {
                                on_done(app, res, cx);
                            }
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = app.update(cx, |app, cx| {
                            if !origin_root.is_empty() && app.repo.root != origin_root {
                                app.ai_busy = false;
                                if let Some(id) = app.ai_generation_toast.take() {
                                    app.toasts.retain(|t| t.id != id);
                                }
                            } else {
                                on_done(app, Err("AI task ended unexpectedly.".into()), cx);
                            }
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(50))
                            .await;
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn generate_stash_message_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI and set your OpenAI-compatible endpoint in Preferences → AI".into();
            self.error = false;
            return;
        }
        if self.ai_busy {
            return;
        }
        let diff = git::run(&self.repo.root, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "HEAD", "--"])
            .or_else(|_| git::run(&self.repo.root, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--"]))
            .unwrap_or_default();
        if diff.trim().is_empty() {
            self.notice = "No working-tree diff found to generate a stash message".into();
            self.error = true;
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let instructions = ai::combine_instructions(&cfg.global_instructions, "");
        let prompt =
            ai::build_stash_message_prompt(&diff, &instructions, cfg.effective_max_prompt_chars());
        self.spawn_ai_with_status(
            "Generating stash message…",
            move |status| ai::call_ai_with_status(&cfg, &prompt, Some(&root), Some(status)),
            |app, res, _cx| match res {
                Ok(raw) => {
                    let (summary, _) = ai::parse_tagged_response(&raw);
                    app.stash_message = summary;
                    app.finish_ai_generation("Generated stash message", None);
                }
                Err(err) => {
                    app.finish_ai_generation("Could not generate stash message", Some(err));
                }
            },
            cx,
        );
    }

    pub(crate) fn generate_commit_message_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI and set your OpenAI-compatible endpoint in Preferences → AI".into();
            self.error = false;
            return;
        }
        if self.ai_busy {
            return;
        }
        let staged = git::run(&self.repo.root, &["diff", "--cached", "--no-ext-diff", "--no-textconv", "--no-color", "--"]).unwrap_or_default();
        let diff = if !staged.trim().is_empty() {
            staged
        } else {
            git::run(&self.repo.root, &["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--"]).unwrap_or_default()
        };
        if diff.trim().is_empty() {
            self.notice = "No staged or unstaged diff found to generate a commit message".into();
            self.error = true;
            return;
        }
        let branch = self.repo.branch.clone();
        let prior_repo_messages = self
            .repo
            .commits
            .iter()
            .take(10)
            .map(|c| c.subject.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let author_name = git::run(&self.repo.root, &["config", "--get", "user.name"])
            .unwrap_or_default()
            .trim()
            .to_string();
        let prior_author_messages = if author_name.is_empty() {
            String::new()
        } else {
            git::run(
                &self.repo.root,
                &["log", "--author", &author_name, "-n", "10", "--format=%s"],
            )
            .unwrap_or_default()
        };
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let instructions =
            ai::combine_instructions(&cfg.global_instructions, &cfg.commit_instructions);
        let prompt = ai::build_commit_message_prompt(
            &diff,
            &branch,
            &prior_repo_messages,
            &prior_author_messages,
            &instructions,
            cfg.effective_max_prompt_chars(),
        );
        self.spawn_ai_with_status(
            "Generating commit message…",
            move |status| ai::call_ai_with_status(&cfg, &prompt, Some(&root), Some(status)),
            |app, res, _cx| match res {
                Ok(raw) => {
                    let (summary, body) = ai::parse_commit_message_response(&raw);
                    app.summary = summary;
                    app.description = body;
                    app.finish_ai_generation("Generated commit message", None);
                }
                Err(err) => {
                    app.finish_ai_generation("Could not generate commit message", Some(err));
                }
            },
            cx,
        );
    }

    pub(crate) fn explain_commit_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI and set your OpenAI-compatible endpoint in Preferences → AI".into();
            self.error = false;
            return;
        }
        if self.ai_busy {
            return;
        }
        let Some(commit) = self
            .selected
            .and_then(|i| self.repo.commits.get(i))
            .or_else(|| self.selected_stash.as_ref().map(|(_, c)| c))
        else {
            return;
        };
        let sha = commit.id.clone();
        let short: String = sha.chars().take(7).collect();
        let message = if commit.body.trim().is_empty() {
            commit.subject.clone()
        } else {
            format!("{}\n\n{}", commit.subject, commit.body.trim())
        };
        let diff = git::run(
            &self.repo.root,
            &[
                "show",
                "--format=",
                "--diff-merges=first-parent",
                "--no-ext-diff",
                "--no-color",
                &sha,
            ],
        )
        .unwrap_or_default();
        if diff.trim().is_empty() {
            self.notice = "This commit has no diff to explain".into();
            self.error = true;
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let instructions =
            ai::combine_instructions(&cfg.global_instructions, &cfg.explain_instructions);
        let prompt = ai::build_explain_commit_prompt(
            &diff,
            &message,
            &instructions,
            cfg.effective_max_prompt_chars(),
        );
        self.spawn_ai_with_status(
            &format!("Explaining commit {short}…"),
            move |status| ai::call_ai_with_status(&cfg, &prompt, Some(&root), Some(status)),
            move |app, res, _cx| match res {
                Ok(raw) => {
                    let (summary, body) = ai::parse_tagged_response(&raw);
                    let formatted = if body.is_empty() {
                        summary
                    } else if summary.is_empty() {
                        body
                    } else {
                        format!("{summary}\n\n{body}")
                    };
                    app.finish_ai_generation(&format!("Explained commit {short}"), None);
                    let title = format!("Commit explanation · {short}");
                    app.open_ai_result_tab(&title, &formatted);
                }
                Err(err) => {
                    app.finish_ai_generation(&format!("Could not explain commit {short}"), Some(err));
                }
            },
            cx,
        );
    }

    pub(crate) fn explain_stash_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI in Preferences → AI to explain stashes".into();
            self.error = false;
            return;
        }
        if self.ai_busy {
            return;
        }
        let Some((stash_ref, commit)) = self.selected_stash.clone() else {
            return;
        };
        let label_name = if commit.subject.trim().is_empty() {
            stash_ref.clone()
        } else {
            commit.subject.clone()
        };
        let diff = git::run(
            &self.repo.root,
            &[
                "stash",
                "show",
                "-p",
                "--include-untracked",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--end-of-options",
                &commit.id,
            ],
        )
        .unwrap_or_default();
        if diff.trim().is_empty() {
            self.notice = "This stash has no diff to explain".into();
            self.error = true;
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let instructions =
            ai::combine_instructions(&cfg.global_instructions, &cfg.explain_instructions);
        let prompt = ai::build_explain_stash_prompt(
            &diff,
            &label_name,
            &instructions,
            cfg.effective_max_prompt_chars(),
        );
        let sref_title = stash_ref.clone();
        self.spawn_ai_with_status(
            &format!("Explaining stash {stash_ref}…"),
            move |status| ai::call_ai_with_status(&cfg, &prompt, Some(&root), Some(status)),
            move |app, res, _cx| match res {
                Ok(raw) => {
                    let (summary, body) = ai::parse_tagged_response(&raw);
                    let formatted = if body.is_empty() {
                        summary
                    } else if summary.is_empty() {
                        body
                    } else {
                        format!("{summary}\n\n{body}")
                    };
                    app.finish_ai_generation(&format!("Explained stash {sref_title}"), None);
                    let title = format!("Stash explanation · {sref_title}");
                    app.open_ai_result_tab(&title, &formatted);
                }
                Err(err) => {
                    app.finish_ai_generation(
                        &format!("Could not explain stash {sref_title}"),
                        Some(err),
                    );
                }
            },
            cx,
        );
    }

    pub(crate) fn compose_commits_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI in Preferences → AI to compose commits".into();
            self.error = false;
            return;
        }
        if self.ai_busy {
            return;
        }
        if self.repo.has_conflicts() {
            self.notice = "Resolve merge conflicts before composing commits with AI".into();
            self.error = true;
            return;
        }
        if let Some(op) = self.repo.pending_operation {
            self.notice = format!(
                "Finish or abort the in-progress {} before composing commits with AI",
                op.name().to_lowercase()
            );
            self.error = true;
            return;
        }
        let files: Vec<String> = self
            .repo
            .files
            .iter()
            .filter(|f| f.is_staged() && !f.path.ends_with('/'))
            .map(|f| f.path.clone())
            .collect();
        if files.is_empty() {
            self.notice = "Stage changes first to compose commits with AI".into();
            self.error = true;
            return;
        }
        let expected_head = git::head_sha(&self.repo.root);
        let expected_index_tree = git::run(&self.repo.root, &["write-tree"])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let diff = git::run(
            &self.repo.root,
            &[
                "-c",
                "core.quotePath=false",
                "-c",
                "diff.noprefix=false",
                "-c",
                "diff.mnemonicPrefix=false",
                "diff",
                "--cached",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--",
            ],
        )
        .unwrap_or_default();
        let extracted_hunks = git::extract_diff_hunks(&diff, &files);
        if extracted_hunks.is_empty() {
            self.notice = "No staged diff hunks to compose".into();
            self.error = true;
            return;
        }
        let hunk_summaries: Vec<(String, String, String)> = extracted_hunks
            .iter()
            .map(|h| (h.id.clone(), h.path.clone(), h.hunk_header.clone()))
            .collect();
        let annotated_diff = git::format_annotated_hunks_diff(&extracted_hunks);
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let branch = self.repo.branch.clone();
        let instructions =
            ai::combine_instructions(&cfg.global_instructions, &cfg.commit_instructions);
        let prompt = ai::build_compose_commits_prompt(
            &hunk_summaries,
            &annotated_diff,
            &branch,
            &instructions,
            cfg.effective_max_prompt_chars(),
        );
        let compose_root = self.repo.root.clone();
        self.spawn_ai_with_status(
            "Composing commits with AI…",
            move |status| ai::call_ai_with_status(&cfg, &prompt, Some(&root), Some(status)),
            move |app, res, _| match res {
                Ok(raw) => match ai::parse_composed_commits_response(&raw, &hunk_summaries) {
                    Ok(plan) => {
                        let used: std::collections::HashSet<&str> = plan
                            .iter()
                            .flat_map(|c| c.hunks.iter().map(String::as_str))
                            .collect();
                        let ungrouped_files: Vec<String> = hunk_summaries
                            .iter()
                            .filter(|(id, _, _)| !used.contains(id.as_str()))
                            .map(|(id, path, _)| format!("{id} ({path})"))
                            .collect();
                        let count = plan.len();
                        let total_hunks = extracted_hunks.len();
                        app.finish_ai_generation(
                            &format!("Proposed {count} commit(s) from {total_hunks} hunk(s) — review before applying"),
                            None,
                        );
                        app.ai_compose = Some(AiComposeState {
                            repo_root: compose_root,
                            expected_head,
                            expected_index_tree,
                            committed_deltas: std::collections::HashMap::new(),
                            title: "Compose Commits with AI".into(),
                            subtitle: format!(
                                "AI grouped {total_hunks} staged diff hunk(s) into {count} logical commit(s). Unstaged changes stay untouched."
                            ),
                            commits: plan,
                            hunks: extracted_hunks,
                            can_apply: true,
                            recompose_head: false,
                            ungrouped_files,
                        });
                    }
                    Err(err) => {
                        app.finish_ai_generation("Could not parse AI commit plan", Some(err));
                    }
                },
                Err(err) => {
                    app.finish_ai_generation("Could not compose commits with AI", Some(err));
                }
            },
            cx,
        );
    }

    pub(crate) fn recompose_commit_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI in Preferences → AI to recompose commits".into();
            self.error = false;
            return;
        }
        if self.ai_busy {
            return;
        }
        if let Some(op) = self.repo.pending_operation {
            self.notice = format!(
                "Finish or abort the in-progress {} before recomposing commits with AI",
                op.name().to_lowercase()
            );
            self.error = true;
            return;
        }
        let Some(index) = self.selected else {
            return;
        };
        let Some(commit) = self.repo.commits.get(index) else {
            return;
        };
        let sha = commit.id.clone();
        let short: String = sha.chars().take(7).collect();
        let single_parent = commit.parents.len() == 1;
        let is_merge = commit.parents.len() > 1;
        let expected_head = git::head_sha(&self.repo.root);
        let is_head = expected_head.as_deref() == Some(sha.as_str());
        let working_tree_clean = self.repo.files.is_empty();
        let can_apply = is_head && single_parent && working_tree_clean;
        let compose_root = self.repo.root.clone();
        let original_message = if commit.body.trim().is_empty() {
            commit.subject.clone()
        } else {
            format!("{}\n\n{}", commit.subject, commit.body.trim())
        };
        let files = git::commit_paths(&self.repo.root, &sha, false).unwrap_or_default();
        if files.is_empty() {
            self.notice = "This commit has no changed files to recompose".into();
            self.error = true;
            return;
        }
        let diff = git::run(
            &self.repo.root,
            &[
                "-c",
                "core.quotePath=false",
                "-c",
                "diff.noprefix=false",
                "-c",
                "diff.mnemonicPrefix=false",
                "show",
                "--format=",
                "--diff-merges=first-parent",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--end-of-options",
                &sha,
                "--",
            ],
        )
        .unwrap_or_default();
        let extracted_hunks = git::extract_diff_hunks(&diff, &files);
        if extracted_hunks.is_empty() {
            self.notice = "This commit has no diff hunks to recompose".into();
            self.error = true;
            return;
        }
        let hunk_summaries: Vec<(String, String, String)> = extracted_hunks
            .iter()
            .map(|h| (h.id.clone(), h.path.clone(), h.hunk_header.clone()))
            .collect();
        let annotated_diff = git::format_annotated_hunks_diff(&extracted_hunks);
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let instructions =
            ai::combine_instructions(&cfg.global_instructions, &cfg.commit_instructions);
        let prompt = ai::build_recompose_commit_prompt(
            &short,
            &original_message,
            &hunk_summaries,
            &annotated_diff,
            &instructions,
            cfg.effective_max_prompt_chars(),
        );
        self.spawn_ai_with_status(
            &format!("Recomposing commit {short}…"),
            move |status| ai::call_ai_with_status(&cfg, &prompt, Some(&root), Some(status)),
            move |app, res, _| match res {
                Ok(raw) => match ai::parse_composed_commits_response(&raw, &hunk_summaries) {
                    Ok(plan) => {
                        let used: std::collections::HashSet<&str> = plan
                            .iter()
                            .flat_map(|c| c.hunks.iter().map(String::as_str))
                            .collect();
                        let ungrouped_files: Vec<String> = hunk_summaries
                            .iter()
                            .filter(|(id, _, _)| !used.contains(id.as_str()))
                            .map(|(id, path, _)| format!("{id} ({path})"))
                            .collect();
                        let count = plan.len();
                        let total_hunks = extracted_hunks.len();
                        let subtitle = if can_apply {
                            format!(
                                "AI proposed splitting HEAD ({short}, {total_hunks} hunks) into {count} commit(s). Applying resets HEAD~1 and commits each hunk group."
                            )
                        } else if !is_head {
                            format!(
                                "AI proposed splitting commit {short} ({total_hunks} hunks) into {count} commit(s). Automatic apply is only available for HEAD."
                            )
                        } else if !working_tree_clean {
                            format!(
                                "AI proposed splitting HEAD ({short}, {total_hunks} hunks) into {count} commit(s). Commit or stash working-tree changes to apply automatically."
                            )
                        } else if is_merge {
                            format!(
                                "AI proposed splitting merge commit {short} into {count} commit(s). Merge commits cannot be recomposed automatically."
                            )
                        } else {
                            format!(
                                "AI proposed splitting root commit {short} into {count} commit(s)."
                            )
                        };
                        app.finish_ai_generation(
                            &format!("Proposed {count} recomposed commit(s) for {short}"),
                            None,
                        );
                        app.ai_compose = Some(AiComposeState {
                            repo_root: compose_root,
                            expected_head,
                            expected_index_tree: None,
                            committed_deltas: std::collections::HashMap::new(),
                            title: format!("Recompose Commit · {short}"),
                            subtitle,
                            commits: plan,
                            hunks: extracted_hunks,
                            can_apply,
                            recompose_head: can_apply,
                            ungrouped_files,
                        });
                    }
                    Err(err) => {
                        app.finish_ai_generation(
                            &format!("Could not parse recomposition plan for {short}"),
                            Some(err),
                        );
                    }
                },
                Err(err) => {
                    app.finish_ai_generation(
                        &format!("Could not recompose commit {short}"),
                        Some(err),
                    );
                }
            },
            cx,
        );
    }

    pub(crate) fn apply_ai_compose(&mut self) {
        if !self.real() || self.task.is_some() {
            return;
        }
        let Some(state) = self.ai_compose.take() else {
            return;
        };
        if !state.can_apply {
            return;
        }
        if state.repo_root != self.repo.root {
            let msg = "Repository changed since this AI commit plan was generated.";
            self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
            self.notice = msg.into();
            self.error = true;
            return;
        }
        if git::head_sha(&self.repo.root) != state.expected_head {
            let msg = "HEAD changed since this AI commit plan was generated. Re-run Compose/Recompose.";
            self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
            self.notice = msg.into();
            self.error = true;
            return;
        }
        if !state.recompose_head && state.expected_index_tree.is_some() {
            let current_index_tree = git::run(&self.repo.root, &["write-tree"])
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if current_index_tree != state.expected_index_tree {
                let msg = "Staged changes were modified since this AI commit plan was generated. Re-run Compose.";
                self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
                self.notice = msg.into();
                self.error = true;
                return;
            }
        }
        let mut committed_deltas = state.committed_deltas;
        let groups: Vec<(String, String, Vec<String>)> = state
            .commits
            .into_iter()
            .map(|c| (c.summary, c.body, c.hunks))
            .collect();
        match git::apply_composed_hunk_commits_with_state(
            &self.repo.root,
            &state.hunks,
            &groups,
            state.recompose_head,
            self.commit_no_verify,
            false,
            &mut committed_deltas,
        ) {
            Ok(n) => {
                let msg = if state.recompose_head {
                    format!("Recomposed HEAD into {n} commit(s)")
                } else {
                    format!("Created {n} composed commit(s)")
                };
                self.show_toast(ToastVariant::Success, "AI Commit Compose", msg.clone(), 4500);
                self.start(&msg, self.repo.root.clone(), Vec::new(), true);
            }
            Err(err) => {
                self.show_toast(
                    ToastVariant::Error,
                    "AI Commit Compose failed",
                    err.clone(),
                    7000,
                );
                self.start("Reload", self.repo.root.clone(), Vec::new(), true);
                self.notice = err;
                self.error = true;
            }
        }
    }

    pub(crate) fn apply_ai_compose_single(&mut self, index: usize) {
        if !self.real() || self.task.is_some() {
            return;
        }
        let Some(mut state) = self.ai_compose.take() else {
            return;
        };
        if !state.can_apply || state.recompose_head || index >= state.commits.len() {
            self.ai_compose = Some(state);
            return;
        }
        if state.repo_root != self.repo.root {
            let msg = "Repository changed since this AI commit plan was generated.";
            self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
            self.notice = msg.into();
            self.error = true;
            return;
        }
        if git::head_sha(&self.repo.root) != state.expected_head {
            let msg = "HEAD changed since this AI commit plan was generated. Re-run Compose.";
            self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
            self.notice = msg.into();
            self.error = true;
            return;
        }
        if state.expected_index_tree.is_some() {
            let current_index_tree = git::run(&self.repo.root, &["write-tree"])
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if current_index_tree != state.expected_index_tree {
                let msg = "Staged changes were modified since this AI commit plan was generated. Re-run Compose.";
                self.show_toast(ToastVariant::Error, "AI Commit Compose", msg, 5000);
                self.notice = msg.into();
                self.error = true;
                return;
            }
        }
        let target = state.commits[index].clone();
        let groups = vec![(target.summary.clone(), target.body.clone(), target.hunks.clone())];
        let keep_remaining_staged = state.commits.len() > 1;
        match git::apply_composed_hunk_commits_with_state(
            &self.repo.root,
            &state.hunks,
            &groups,
            false,
            self.commit_no_verify,
            keep_remaining_staged,
            &mut state.committed_deltas,
        ) {
            Ok(_) => {
                state.commits.remove(index);
                state.expected_head = git::head_sha(&self.repo.root);
                let remaining = state.commits.len();
                let msg = format!("Committed \"{}\"", target.summary);
                self.show_toast(ToastVariant::Success, "Commit created", msg.clone(), 4000);
                if remaining > 0 {
                    state.subtitle = format!(
                        "{remaining} composed commit(s) remaining. Commit individually or apply all remaining below."
                    );
                    self.ai_compose = Some(state);
                }
                self.start(&msg, self.repo.root.clone(), Vec::new(), true);
            }
            Err(err) => {
                self.ai_compose = Some(state);
                self.show_toast(
                    ToastVariant::Error,
                    "Commit failed",
                    err.clone(),
                    7000,
                );
                self.notice = err;
                self.error = true;
            }
        }
    }

    pub(crate) fn review_commit_ai(&mut self, commit_index: usize, cx: &mut Context<Self>) {
        let Some(commit) = self.repo.commits.get(commit_index) else {
            return;
        };
        let sha = commit.id.clone();
        let short: String = sha.chars().take(7).collect();
        let context = format!(
            "Commit: {sha}\nCommit message:\n{}\n\n{}",
            commit.subject,
            commit.body.trim()
        );
        self.review_changes_ai(
            "Commit review",
            format!("commit {short}"),
            "this Git commit",
            context,
            move |root| {
                git::run(
                    root,
                    &[
                        "show",
                        "--format=",
                        "--diff-merges=first-parent",
                        "--no-ext-diff",
                        "--no-textconv",
                        "--no-color",
                        &sha,
                        "--",
                    ],
                )
                .map(|patch| git::ReviewDiff {
                    patch,
                    rename_warning: None,
                })
            },
            cx,
        );
    }

    pub(crate) fn review_staged_ai(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        let context = path.as_ref().map_or_else(
            || "All staged changes".to_string(),
            |path| format!("Staged file: {path}"),
        );
        self.review_changes_ai(
            "Staged changes review",
            path.as_ref().map_or_else(
                || "staged changes".to_string(),
                |path| format!("staged changes to {path}"),
            ),
            "these staged Git changes",
            context,
            move |root| git::staged_review_diff(root, path.as_deref()),
            cx,
        );
    }

    pub(crate) fn explain_gitlab_mr_ai(&mut self, cx: &mut Context<Self>) {
        if !self.real() || self.ai_busy {
            return;
        }
        let Some(viewer) = self.gitlab_mr_viewer.as_ref() else {
            return;
        };
        let gitlab::GitLabRepoState::Connected { project, .. } = &self.gitlab_repo_state else {
            return;
        };
        let cfg = self.session.preferences.ai.clone();
        if !cfg.enabled || cfg.provider.is_agent() {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice =
                "Choose a local or hosted AI service in Preferences → AI to explain merge requests."
                    .into();
            self.error = false;
            cx.notify();
            return;
        }

        let iid = viewer.mr.iid;
        let project = project.clone();
        let server_url = self.session.preferences.gitlab.server_url.clone();
        let target = format!("merge request !{iid}");
        let result_title = format!("Merge request explanation · !{iid}");
        self.spawn_ai_with_status(
            &format!("Explaining {target}…"),
            move |status| {
                let server_url = gitlab::normalize_server_url(&server_url)?;
                let token = gitlab::load_token_keychain(&server_url)?
                    .ok_or_else(|| "No GitLab token saved in Keychain".to_string())?;
                let detail =
                    gitlab::fetch_merge_request_detail(&server_url, &token, project.id, iid)?;
                let changes =
                    gitlab::fetch_merge_request_changes(&server_url, &token, project.id, iid)?;
                let commits =
                    gitlab::fetch_mr_commit_messages(&server_url, &token, project.id, iid).ok();
                let (context, patch) =
                    gitlab::format_mr_explanation_input(&project, &detail, &changes, commits.as_deref());
                let instructions =
                    ai::combine_instructions(&cfg.global_instructions, &cfg.explain_instructions);
                let prompt = ai::build_explain_mr_prompt(
                    &context,
                    &patch,
                    &instructions,
                    cfg.effective_max_prompt_chars(),
                );
                let response = ai::call_ai_with_status(&cfg, &prompt, None, Some(status))?;
                if response.trim().is_empty() {
                    return Err("The AI service returned an empty explanation.".into());
                }
                Ok(format!("# {}\n\n{}", detail.mr.title, response.trim()))
            },
            move |app, result, _cx| match result {
                Ok(text) => {
                    app.finish_ai_generation(&format!("Explained {target}"), None);
                    app.open_ai_result_tab(&result_title, &text);
                }
                Err(err) => {
                    app.finish_ai_generation(&format!("Could not explain {target}"), Some(err));
                }
            },
            cx,
        );
    }

    pub(crate) fn review_gitlab_mr_ai(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = self.gitlab_mr_viewer.as_ref() else {
            return;
        };
        let mr = viewer.mr.clone();
        let loaded_changes = viewer.changes.as_ref();
        let project_id = match &self.gitlab_repo_state {
            gitlab::GitLabRepoState::Connected { project, .. } => project.id,
            _ => return,
        };
        let server_url = self.session.preferences.gitlab.server_url.clone();
        let target = format!("Merge Request !{} ({})", mr.iid, mr.title);
        let (context, preloaded_patch) = if let Some(changes) = loaded_changes {
            let (ctx, patch) = gitlab::format_mr_review_input(&mr, changes);
            (ctx, Some(patch))
        } else {
            let (ctx, _) = gitlab::format_mr_review_input(&mr, &[]);
            (ctx, None)
        };
        let mr_iid = mr.iid;
        self.review_changes_ai(
            "Merge Request Review (Local)",
            target,
            "this GitLab Merge Request (strictly local review; nothing is posted to GitLab)",
            context,
            move |_root| {
                if let Some(patch) = preloaded_patch {
                    return Ok(git::ReviewDiff {
                        patch,
                        rename_warning: None,
                    });
                }
                let norm = gitlab::normalize_server_url(&server_url)?;
                let token = gitlab::load_token_keychain(&norm)?
                    .ok_or_else(|| "No GitLab token saved in Keychain".to_string())?;
                let changes = gitlab::fetch_merge_request_changes(&norm, &token, project_id, mr_iid)?;
                let (_, patch) = gitlab::format_mr_review_input(&mr, &changes);
                Ok(git::ReviewDiff {
                    patch,
                    rename_warning: None,
                })
            },
            cx,
        );
    }

    fn review_changes_ai(
        &mut self,
        title: &'static str,
        target: String,
        subject: &'static str,
        context: String,
        load_diff: impl FnOnce(&str) -> Result<git::ReviewDiff, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.real() || self.ai_busy {
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = format!("Enable and configure AI in Preferences → AI to review {target}");
            self.error = false;
            cx.notify();
            return;
        }
        let cfg = self.session.preferences.ai.clone();
        let root = self.repo.root.clone();
        let review_title = format!("Reviewing {target}…");
        self.spawn_ai_with_status(
            &review_title,
            move |status| {
                let diff = load_diff(&root)?;
                let limitation = diff.rename_warning.map(|warning| {
                    format!("Review input is incomplete. Modified renames may appear as additions or deletions.\n{warning}")
                });
                if diff.patch.trim().is_empty() {
                    return Err(limitation.unwrap_or_else(|| "There are no changes to review.".into()));
                }
                let context = match &limitation {
                    Some(warning) => format!("{context}\n\n{warning}"),
                    None => context,
                };
                let instructions = ai::combine_instructions(&cfg.global_instructions, "");
                let prompt = ai::build_review_prompt(
                    subject,
                    &context,
                    &diff.patch,
                    &instructions,
                    cfg.effective_max_prompt_chars(),
                );
                let review = ai::call_review_ai_with_status(&cfg, &prompt, &root, Some(status))?;
                if review.trim().is_empty() {
                    return Err("The AI returned an empty review.".into());
                }
                Ok((review, limitation))
            },
            move |app, result, _cx| match result {
                Ok((review, limitation)) => {
                    app.finish_ai_generation(&format!("Reviewed {target}"), None);
                    let heading = match limitation {
                        Some(warning) => format!("{target}\n\n{warning}"),
                        None => target,
                    };
                    let text = format!("{heading}\n\n{}", review.trim());
                    app.open_ai_result_tab(title, &text);
                }
                Err(err) => app.finish_ai_generation(&format!("Could not review {target}"), Some(err)),
            },
            cx,
        );
    }

    fn toggle_amend(&mut self) {
        if !self.real() || !self.repo.has_head || self.task.is_some() {
            return;
        }
        if self.draft_before_amend.is_some() {
            self.cancel_amend();
            return;
        }
        if self.repo.pending_operation.is_some() {
            self.notice = "Finish or abort the Git operation in progress first.".into();
            self.error = true;
            return;
        }
        let branch = git::current_branch(&self.repo.root);
        match git::run(
            &self.repo.root,
            &[
                "show",
                "-s",
                "--no-notes",
                "--no-show-signature",
                "--format=%H%x00%s%x00%b",
                "HEAD",
                "--",
            ],
        ) {
            Ok(message) => {
                let mut parts = message.splitn(3, '\0');
                if let (Some(head), Some(summary), Some(description)) =
                    (parts.next(), parts.next(), parts.next())
                {
                    self.draft_before_amend = Some(AmendDraft {
                        summary: std::mem::replace(&mut self.summary, summary.into()),
                        description: std::mem::replace(
                            &mut self.description,
                            description.trim_end_matches('\n').into(),
                        ),
                        target: (branch, Some(head.to_owned())),
                    });
                }
            }
            Err(error) => {
                self.notice = error;
                self.error = true;
            }
        }
    }

    fn cancel_amend(&mut self) {
        if let Some(draft) = self.draft_before_amend.take() {
            self.summary = draft.summary;
            self.description = draft.description;
        }
    }

    fn commit_and_push(&mut self) {
        if !self.can_commit() {
            return;
        }
        self.push_after_commit = true;
        self.commit();
    }

    pub(crate) fn active_missing_hooks_warning(&self) -> Option<&git::MissingHooksWarning> {
        if !self.real()
            || self.commit_no_verify
            || self.hooks_warning_dismissed.contains(&self.repo.root)
        {
            return None;
        }
        self.repo.missing_hooks_warning.as_ref()
    }

    fn commit(&mut self) {
        if !self.can_commit() {
            return;
        }
        if let Some(warn) = self.active_missing_hooks_warning().cloned() {
            let prompt = format!(
                "{}\n\nRecommended: run `{}` in the terminal before committing.\n\nDo you want to commit anyway?",
                warn.detail, warn.install_hint
            );
            self.dialog("Commit without Git hooks", &prompt);
            return;
        }
        self.execute_commit();
    }

    fn execute_commit(&mut self) {
        if !self.can_commit() {
            return;
        }
        let message = if self.description.trim().is_empty() {
            self.summary.clone()
        } else {
            format!("{}\n\n{}", self.summary, self.description)
        };
        let mut args = vec!["commit"];
        if self.draft_before_amend.is_some() {
            args.push("--amend");
        }
        if self.commit_no_verify {
            args.push("--no-verify");
        }
        if self.commit_signoff {
            args.push("--signoff");
        }
        if self.commit_no_gpg_sign {
            args.push("--no-gpg-sign");
        }
        args.extend(["-m", &message]);
        self.action("Commit", &args);
    }
    fn confirm_dialog(&mut self) {
        if self.task.is_some() {
            return;
        }
        let Some(d) = self.dialog.take() else { return };
        if d.repository.as_deref().is_some_and(|root| root != self.repo.root) {
            self.notice = "The active repository changed. Reopen the action and try again.".into();
            self.error = true;
            return;
        }
        if let Some((branch, head)) = &d.history_target {
            if (head.is_none() && !matches!(d.kind.as_str(), "Discard all changes" | "Merge branch")) || git::head_sha(&self.repo.root) != *head ||
                git::current_branch(&self.repo.root).as_deref().unwrap_or("Detached HEAD") != branch {
                self.notice = "The current branch or commit changed. Reopen the action to review it.".into();
                self.error = true;
                return;
            }
        }
        if d.stash_snapshot.as_ref().is_some_and(|expected| expected != &self.repo.stash_ids) {
            self.notice = "The stash list changed. Review it and try the action again.".into();
            self.error = true;
            return;
        }
        if let Some((reference, tip)) = &d.ref_snapshot {
            if tip.is_none() || git::head_of_ref(&self.repo.root, reference) != *tip {
                self.notice = "The branch or tag changed. Reopen the confirmation.".into();
                self.error = true;
                return;
            }
        }
        let v = match d.kind.as_str() {
            "Discard file changes" | "Restore file version" | "Remove worktree" => d.value.as_str(),
            _ => d.value.trim(),
        };
        match d.kind.as_str() {
            "Commit without Git hooks" => {
                self.hooks_warning_dismissed.insert(self.repo.root.clone());
                self.execute_commit();
            }
            "Create branch" => {
                if v.is_empty() || v.starts_with('-') {
                    self.notice = "Enter a valid branch name that does not start with '-'.".into();
                    self.error = true;
                } else {
                    self.action("Create branch", &["switch", "-c", v]);
                }
            }
            "Create branch at commit" if !d.extra.is_empty() => {
                if v.is_empty() || v.starts_with('-') {
                    self.notice = "Enter a valid branch name that does not start with '-'.".into();
                    self.error = true;
                } else {
                    self.action("Create branch", &["switch", "-c", v, "--", &d.extra]);
                }
            }
            "Checkout commit" if !v.is_empty() => {
                self.action("Checkout commit", &["switch", "--detach", "--", v])
            }
            "Checkout branch" => self.action("Checkout branch", &["switch", "--", v]),
            "Merge branch" => {
                let mut args = vec!["merge", "--no-edit"];
                match d.merge_mode {
                    1 => args.push("--no-ff"),
                    2 => args.push("--ff-only"),
                    3 => args.push("--squash"),
                    _ => {}
                }
                let local_ref = format!("refs/heads/{v}");
                let target = if self.repo.branches.iter().any(|name| name == v) { &local_ref } else { v };
                args.extend(["--", target]);
                self.action("Merge branch", &args);
            }
            "Run maintenance" => self.action("Maintenance", &["maintenance", "run", "--auto"]),
            "Restore file version" if !v.is_empty() && !d.extra.is_empty() => {
                self.action("Restore file", &["restore", "--staged", "--worktree", "--overlay", "--no-recurse-submodules", &format!("--source={}", d.extra), "--", v])
            }
            "Rebase onto branch" => {
                let reference = Self::branch_ref(v, false);
                let target = if self.repo.branches.iter().any(|branch| branch == v) { &reference } else { v };
                self.action("Rebase branch", &["rebase", "--no-update-refs", "--no-autostash", "--", target])
            }
            "Delete branch" => self.action("Delete branch", &["branch", "-d", "--", v]),
            "Force delete branch" => self.action("Force delete branch", &["branch", "-D", "--", v]),
            "Delete remote branch" if !v.is_empty() => {
                match d.remote_branch_target {
                    Some(Ok((remote, source, tip))) => {
                        if git::remote_branch_target(&self.repo.root, v).as_ref()
                            != Ok(&(remote.clone(), source.clone()))
                        {
                            self.notice = "The remote branch mapping changed. Reopen the confirmation.".into();
                            self.error = true;
                            return;
                        }
                        let lease = format!("--force-with-lease={source}:{tip}");
                        self.action("Delete remote branch", &["push", &lease, "--delete", "--", &remote, &source]);
                    }
                    Some(Err(error)) => {
                        self.notice = error;
                        self.error = true;
                    }
                    None => {}
                }
            }
            "Push all tags" => {
                if self.remote_names().is_empty() {
                    self.notice = "Add a remote before pushing tags.".into();
                    self.error = true;
                    return;
                }
                let remote = self.primary_remote();
                self.action("Push all tags", &["push", "--tags", "--", &remote]);
            }
            "Rename branch" if !v.is_empty() && !d.extra.is_empty() => {
                self.action("Rename branch", &["branch", "-m", "--", &d.extra, v])
            }
            "Checkout remote branch" if !v.is_empty() => {
                self.checkout_remote_branch(v);
            }
            "Checkout tag" if !v.is_empty() => {
                let tag_ref = format!("refs/tags/{v}");
                self.action("Checkout tag", &["switch", "--detach", "--", &tag_ref]);
            }
            "Delete tag" if !v.is_empty() => self.action("Delete tag", &["tag", "-d", "--", v]),
            "Delete tag from remote" if !v.is_empty() && !d.extra.is_empty() => {
                if let Some((reference, Some(tip))) = &d.ref_snapshot {
                    let lease = format!("--force-with-lease={reference}:{tip}");
                    self.action("Delete remote tag", &["push", &lease, "--delete", "--", &d.extra, reference]);
                }
            }
            "Push tag" if !v.is_empty() => {
                if self.remote_names().is_empty() {
                    self.notice = "Add a remote before pushing tags.".into();
                    self.error = true;
                    return;
                }
                let remote = self.primary_remote();
                let tag_ref = format!("refs/tags/{v}");
                self.action("Push tag", &["push", "--", &remote, &tag_ref]);
            }
            "Force push (with lease)" => {
                let branch = self.repo.branch.trim().to_string();
                self.push_branch(&branch, true);
            }
            "Add to .gitignore" if !v.is_empty() => {
                if self.real() {
                    match git::append_gitignore(&self.repo.root, v) {
                        Ok(msg) => {
                            self.notice = msg;
                            self.error = false;
                            self.action("Update .gitignore", &[]);
                        }
                        Err(err) => {
                            self.notice = err;
                            self.error = true;
                        }
                    }
                }
            }
            "Add worktree" if !v.is_empty() && !d.extra.is_empty() => {
                self.action("Add worktree", &["worktree", "add", "--", v, &d.extra])
            }
            "Remove worktree" if !v.is_empty() => {
                self.action("Remove worktree", &["worktree", "remove", "--", v])
            }
            "Update submodule" if !v.is_empty() => self.action(
                "Update submodule",
                &["submodule", "update", "--init", "--recursive", "--", v],
            ),
            "Add submodule" if !v.is_empty() && !d.extra.trim().is_empty() => {
                let local_path = d.extra.trim();
                if v.starts_with('-') || local_path.starts_with('-') {
                    self.notice = "Submodule URL and path cannot start with '-'.".into();
                    self.error = true;
                } else {
                    self.action("Add submodule", &["submodule", "add", "--", v, local_path]);
                }
            }
            "Create tag" => {
                if v.is_empty() || v.starts_with('-') {
                    self.notice = "Enter a valid tag name that does not start with '-'.".into();
                    self.error = true;
                } else {
                    let msg = d.extra.trim();
                    if msg.is_empty() {
                        self.action("Create tag", &["tag", "--", v]);
                    } else {
                        self.action("Create annotated tag", &["tag", "-a", "-m", msg, "--", v]);
                    }
                }
            }
            "Create tag at commit" => {
                if v.is_empty() || v.starts_with('-') {
                    self.notice = "Enter a valid tag name that does not start with '-'.".into();
                    self.error = true;
                } else {
                    let id = self
                        .selected
                        .and_then(|i| self.repo.commits.get(i))
                        .map(|c| c.id.clone())
                        .unwrap_or_else(|| "HEAD".into());
                    let msg = d.extra.trim();
                    if msg.is_empty() {
                        self.action("Create tag", &["tag", "--", v, &id]);
                    } else {
                        self.action("Create annotated tag", &["tag", "-a", "-m", msg, "--", v, &id]);
                    }
                }
            }
            "Remove remote" if !v.is_empty() => {
                self.action("Remove remote", &["remote", "remove", "--", v])
            }
            "Edit remote URL" if !v.is_empty() && !d.extra.is_empty() => {
                self.action("Edit remote URL", &["remote", "set-url", "--", v, &d.extra])
            }
            "Set upstream & push" if !v.is_empty() => {
                self.open_set_upstream_prompt(v, UpstreamPromptIntent::Push);
            }
            "Save stash" => {
                let scope = if d.stash_staged_only {
                    "--staged"
                } else {
                    "--include-untracked"
                };
                let message = if v.is_empty() {
                    "Saved from GitScylla"
                } else {
                    v
                };
                self.action("Save stash", &["stash", "push", scope, "-m", message]);
            }
            "Apply stash" | "Pop stash" => {
                if !v.is_empty() && v.starts_with('-') {
                    self.notice = "Invalid stash reference.".into();
                    self.error = true;
                    return;
                }
                let command = if d.kind == "Apply stash" {
                    "apply"
                } else {
                    "pop"
                };
                let mut args = vec!["stash", command];
                if d.restore_stash_index {
                    args.push("--index");
                }
                if !v.is_empty() {
                    args.push(v);
                }
                self.action(&d.kind, &args);
            }
            "Drop stash" => {
                if v.is_empty() || v.starts_with('-') {
                    self.notice = "Invalid stash reference.".into();
                    self.error = true;
                } else {
                    self.action("Drop stash", &["stash", "drop", v]);
                }
            }
            "Clear all stashes" => self.action("Clear stashes", &["stash", "clear"]),
            "Create branch from stash" if !v.is_empty() && !d.extra.is_empty() => {
                if v.starts_with('-') || d.extra.starts_with('-') {
                    self.notice = "Enter a valid branch name that does not start with '-'.".into();
                    self.error = true;
                } else {
                    self.action("Stash branch", &["stash", "branch", v, &d.extra]);
                }
            }
            "Edit stash message" if !v.is_empty() && !d.extra.is_empty() => {
                match git::amend_stash_message(&self.repo.root, &d.extra, v) {
                    Ok(msg) => {
                        self.notice = msg;
                        self.error = false;
                        self.action("Refresh", &[]);
                    }
                    Err(err) => {
                        self.notice = err;
                        self.error = true;
                    }
                }
            }
            "Cherry-pick commit" if !v.is_empty() && !v.starts_with('-') => {
                let is_merge = self
                    .repo
                    .commits
                    .iter()
                    .find(|c| c.id == v)
                    .is_some_and(|c| c.parents.len() > 1);
                let mut args = vec!["cherry-pick"];
                if is_merge {
                    args.extend(["-m", "1"]);
                }
                if d.no_commit {
                    args.push("--no-commit");
                    args.extend(["--end-of-options", v]);
                    self.action("Cherry-pick (no commit)", &args);
                } else {
                    args.extend(["--end-of-options", v]);
                    self.action("Cherry-pick", &args);
                }
            }
            "Skip commit" | "Abort operation" => {
                if d.pending_operation != self.repo.pending_operation {
                    self.notice = "The Git operation changed. Review the repository and try again.".into();
                    self.error = true;
                    return;
                }
                if let Some(operation) = d.pending_operation {
                    let flag = if d.kind == "Skip commit" {
                        if !operation.can_skip() {
                            return;
                        }
                        "--skip"
                    } else {
                        "--abort"
                    };
                    self.action(
                        &d.kind,
                        &["-c", "core.editor=true", operation.command(), flag],
                    );
                }
            }
            "Revert commit" if !v.is_empty() && !v.starts_with('-') => {
                let is_merge = self
                    .repo
                    .commits
                    .iter()
                    .find(|c| c.id == v)
                    .is_some_and(|c| c.parents.len() > 1);
                let mut args = vec!["revert"];
                if is_merge {
                    args.extend(["-m", "1"]);
                }
                if d.no_commit {
                    args.push("--no-commit");
                    args.extend(["--end-of-options", v]);
                    self.action("Revert (no commit)", &args);
                } else {
                    args.push("--no-edit");
                    args.extend(["--end-of-options", v]);
                    self.action("Revert", &args);
                }
            }
            "Drop commit" if !v.is_empty() && !v.starts_with('-') => {
                let parent = format!("{v}^");
                self.action(
                    "Drop commit",
                    &["-c", "core.editor=true", "rebase", "--no-update-refs", "--no-autostash", "--no-rebase-merges", "--reapply-cherry-picks", "--empty=keep", "--onto", &parent, "--", v],
                );
            }
            "Reset Soft" if !v.is_empty() && !v.starts_with('-') => {
                self.action("Reset Soft", &["reset", "--soft", "--end-of-options", v])
            }
            "Reset Mixed" if !v.is_empty() && !v.starts_with('-') => {
                self.action("Reset Mixed", &["reset", "--mixed", "--end-of-options", v])
            }
            "Reset Hard" if !v.is_empty() && !v.starts_with('-') => {
                self.action("Reset Hard", &["reset", "--hard", "--no-recurse-submodules", "--end-of-options", v])
            }
            "Initialize existing folder" => {
                let target_dir = d.extra.clone();
                if !target_dir.is_empty() {
                    let branch = self.session.preferences.default_branch_name.trim();
                    let args = if branch.is_empty() || branch.starts_with('-') {
                        vec!["init".into()]
                    } else {
                        vec!["init".into(), "-b".into(), branch.to_string()]
                    };
                    self.start("Initialize repository", target_dir, args, true);
                }
            }
            "Discard all changes" => {
                self.action("Discard all changes", &[]);
            }
            "Discard file changes" if !v.is_empty() => {
                if self.real() {
                    let untracked = d.extra == "untracked";
                    let result = d.discard_file_snapshot
                        .unwrap_or_else(|| Err("Reopen the discard confirmation.".into()))
                        .and_then(|snapshot| snapshot.discard(&self.repo.root, v, untracked));
                    match result {
                        Ok(_) => self.action("Discard file", &[]),
                        Err(error) => {
                            self.notice = error;
                            self.error = true;
                        }
                    }
                }
            }
            "Add remote" => self.action("Add remote", &["remote", "add", "--", v, &d.extra]),
            "Git Credentials" => {
                if let Some(ctx) = self.pending_auth_retry.take() {
                    let username = v.to_string();
                    let password = d.extra.clone();
                    let save = d.save_credentials;
                    let pull_target = ctx.pull_target.clone();
                    let url = ctx.url_hint.clone();
                    let label = ctx.label.clone();
                    let path = ctx.path.clone();
                    let args_owned = ctx.args.clone();
                    let reload = ctx.reload;
                    let pull_upstream = ctx.pull_upstream.clone();
                    let load_path = ctx.load_path.clone();
                    let cmd_desc = format!("git {}", args_owned.join(" "));
                    let (tx, rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        let result = (|| {
                            if args_owned.first().is_some_and(|arg| arg != "clone") && !git::is_own_git_repo_root(&path) {
                                return Err("Reopen the repository before retrying.".into());
                            }
                            if let Some(expected) = &pull_target {
                                git::guard_history_target(&path, expected)?;
                            }
                            let run = |args: &[&str]| {
                                git::run_with_credentials(
                                    &path, args, &username, &password, save, &url,
                                )
                            };
                            if let Some(upstream) = pull_upstream {
                                git::guard_history_operation(&path)?;
                                upstream.configure(&path, run)?;
                            }
                            if let Some(expected) = &pull_target {
                                git::guard_history_target(&path, expected)?;
                            }
                            let arg_refs: Vec<&str> = args_owned.iter().map(String::as_str).collect();
                            let output = run(&arg_refs)?;
                            let repo = if reload {
                                git::load(&load_path).map(Some)
                            } else {
                                Ok(None)
                            };
                            Ok((output, repo))
                        })();
                        let _ = tx.send(result);
                    });
                    self.notice = format!("Authenticating · {label}");
                    self.error = false;
                    self.task = Some(Task {
                        rx,
                        label,
                        command: cmd_desc,
                        history_only: false,
                        undo_before: None,
                        undo_direction: 0,
                        retry_ctx: Some(ctx),
                    });
                }
            }
            "Clone repository" => {
                let source = v.to_string();
                if source.is_empty() {
                    self.notice = "Enter a repository URL to clone.".into();
                    self.error = true;
                    return;
                }
                let raw_dest = d.extra.trim();
                let dest = platform::expand_tilde(raw_dest);
                let Some(parent) = std::path::Path::new(&dest).parent()
                    .filter(|parent| parent.is_absolute() && parent.is_dir())
                    .and_then(std::path::Path::to_str)
                    .map(str::to_owned)
                else {
                    self.notice = "Choose an existing folder for the clone destination.".into();
                    self.error = true;
                    return;
                };
                let shallow = d.shallow_clone;
                let sparse = d.sparse_checkout;
                let clone_branch = d
                    .clone_branch
                    .as_deref()
                    .map(str::trim)
                    .filter(|b| !b.is_empty())
                    .map(str::to_string);
                let mut cmd_desc = String::from("git clone");
                let mut args_owned: Vec<String> = vec!["clone".into()];
                if let Some(branch) = &clone_branch {
                    cmd_desc.push_str(&format!(" --branch {branch}"));
                    args_owned.push("--branch".into());
                    args_owned.push(branch.clone());
                }
                if shallow {
                    cmd_desc.push_str(" --depth 1");
                    args_owned.push("--depth".into());
                    args_owned.push("1".into());
                }
                if sparse {
                    cmd_desc.push_str(" --sparse");
                    args_owned.push("--sparse".into());
                }
                args_owned.push("--".into());
                args_owned.push(source.clone());
                args_owned.push(dest.clone());
                let retry_ctx = Some(RetryContext {
                    label: "Clone repository".into(),
                    path: parent.clone(),
                    args: args_owned.clone(),
                    reload: true,
                    load_path: dest.clone(),
                    url_hint: source.clone(),
                    pull_target: None,
                    pull_upstream: None,
                });
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let result = (|| {
                        let arg_refs: Vec<&str> = args_owned.iter().map(String::as_str).collect();
                        let output = git::run_network_action(&parent, &arg_refs)?;
                        Ok((output, git::load(&dest).map(Some)))
                    })();
                    let _ = tx.send(result);
                });
                self.task = Some(Task {
                    rx,
                    label: "Clone repository".into(),
                    command: cmd_desc,
                    history_only: false,
                    undo_before: None,
                    undo_direction: 0,
                    retry_ctx,
                });
            }
            _ => {}
        }
    }

    fn preview_stash(&mut self, stash: &str) {
        self.select_stash(stash);
    }
}

static RENDER_ZOOM_BITS: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0x3f80_0000); // 1.0f32
static RENDER_REVIEW_FONT_BITS: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0x4150_0000); // 13.0f32

pub(crate) fn set_render_zoom(scale: f32) {
    let clamped = scale.clamp(0.5, 2.0);
    RENDER_ZOOM_BITS.store(clamped.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn set_render_review_font(size: f32) {
    let clamped = size.clamp(9.5, 20.0);
    RENDER_REVIEW_FONT_BITS.store(clamped.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn current_render_review_font() -> f32 {
    f32::from_bits(RENDER_REVIEW_FONT_BITS.load(std::sync::atomic::Ordering::Relaxed))
        .clamp(9.5, 20.0)
}

pub(crate) fn current_render_zoom() -> f32 {
    f32::from_bits(RENDER_ZOOM_BITS.load(std::sync::atomic::Ordering::Relaxed)).clamp(0.5, 2.0)
}

pub(crate) fn tpx(size: f32) -> gpui::Pixels {
    px((size * current_render_zoom()).max(7.0))
}

thread_local! {
    static RENDER_UI_FONT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static RENDER_GRAPH_FONT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static RENDER_CODE_FONT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static RENDER_TERMINAL_FONT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

pub(crate) fn set_render_fonts(m: &UiMetrics) {
    RENDER_UI_FONT.with(|f| f.borrow_mut().clone_from(&m.ui_font_family));
    RENDER_GRAPH_FONT.with(|f| f.borrow_mut().clone_from(&m.graph_font_family));
    RENDER_CODE_FONT.with(|f| f.borrow_mut().clone_from(&m.code_font_family));
    RENDER_TERMINAL_FONT.with(|f| f.borrow_mut().clone_from(&m.terminal_font_family));
}

pub(crate) fn ui_font() -> Option<String> {
    RENDER_UI_FONT.with(|f| {
        let s = f.borrow();
        (!s.trim().is_empty()).then(|| s.clone())
    })
}

pub(crate) fn graph_font() -> Option<String> {
    RENDER_GRAPH_FONT.with(|f| {
        let s = f.borrow();
        if !s.trim().is_empty() {
            Some(s.clone())
        } else {
            ui_font()
        }
    })
}

pub(crate) fn code_font() -> String {
    RENDER_CODE_FONT.with(|f| {
        let s = f.borrow();
        if !s.trim().is_empty() {
            s.clone()
        } else {
            crate::platform::MONO_FONT.to_string()
        }
    })
}

pub(crate) fn terminal_font() -> String {
    RENDER_TERMINAL_FONT.with(|f| {
        let s = f.borrow();
        if !s.trim().is_empty() {
            s.clone()
        } else {
            code_font()
        }
    })
}

pub(crate) fn collect_user_fonts(mut raw: Vec<String>) -> Vec<String> {
    raw.retain(|name| {
        let t = name.trim();
        !t.is_empty() && !t.starts_with('.')
    });
    raw.sort_by_key(|name| name.to_lowercase());
    raw.dedup();
    raw
}

#[derive(Clone, Debug)]
pub(crate) struct FileEditState {
    pub(crate) repo_root: String,
    pub(crate) path: String,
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
        if self.undo_stack.len() > 200 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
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
    LaunchpadSearch,
    ConsoleSearch,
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
    AiTimeout,
    AiMaxTokens,
    AiMaxPromptChars,
    AiGlobalInstructions,
    AiCommitInstructions,
    AiExplainInstructions,
    GitLabServerUrl,
    GitLabToken,
    RebaseReword(usize),
}

#[cfg(target_os = "macos")]
fn set_macos_app_icon() {
    use std::ffi::{c_char, c_void, CString};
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
        let msg1_cstr: extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let msg2_bytes: extern "C" fn(*mut c_void, *mut c_void, *const c_void, usize) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const c_void);
        let msg_void0: extern "C" fn(*mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const c_void);
        let msg_void1: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const c_void);
        let msg_set_file_icon: extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void, usize) -> bool =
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

        // Also stamp the icon onto the executable file itself so Finder/Dock/Cmd-Tab cache it.
        if let Ok(exe_path) = std::env::current_exe() {
            if let Ok(c_path) = CString::new(exe_path.to_string_lossy().as_bytes()) {
                let ns_str_cls = objc_getClass(c"NSString".as_ptr());
                let ns_path = msg1_cstr(
                    ns_str_cls,
                    sel_registerName(c"stringWithUTF8String:".as_ptr()),
                    c_path.as_ptr(),
                );
                let ws_cls = objc_getClass(c"NSWorkspace".as_ptr());
                let ws = msg0(ws_cls, sel_registerName(c"sharedWorkspace".as_ptr()));
                if !ns_path.is_null() && !ws.is_null() {
                    let _ = msg_set_file_icon(
                        ws,
                        sel_registerName(c"setIcon:forFile:options:".as_ptr()),
                        image,
                        ns_path,
                        0,
                    );
                }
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
                    close_entity.update(cx, |app, _| {
                        app.save_closing_workspace(window, last_workspace);
                    });
                    true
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
    session.write();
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
            sig_status: String::new(),
            signer: String::new(),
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

    #[test]
    fn ui_font_roles_filter_hidden_fonts_and_inherit_defaults() {
        let fonts = collect_user_fonts(vec![
            ".SF NS".into(),
            "Menlo".into(),
            "Inter".into(),
            "Menlo".into(),
            "  ".into(),
        ]);
        assert_eq!(fonts, vec!["Inter", "Menlo"]);

        let mut m = UiMetrics::default();
        set_render_fonts(&m);
        assert_eq!(ui_font(), None);
        assert_eq!(graph_font(), None);
        assert_eq!(code_font(), crate::platform::MONO_FONT);
        assert_eq!(terminal_font(), crate::platform::MONO_FONT);

        UiFontRole::Ui.set(&mut m, "Inter".into());
        UiFontRole::Code.set(&mut m, "JetBrains Mono".into());
        set_render_fonts(&m);
        assert_eq!(ui_font().as_deref(), Some("Inter"));
        assert_eq!(graph_font().as_deref(), Some("Inter"));
        assert_eq!(code_font(), "JetBrains Mono");
        assert_eq!(terminal_font(), "JetBrains Mono");

        UiFontRole::Terminal.set(&mut m, "Menlo".into());
        set_render_fonts(&m);
        assert_eq!(terminal_font(), "Menlo");
    }
}
