//! Customizable UI typography sizes, spacing, and font-family preferences.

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
