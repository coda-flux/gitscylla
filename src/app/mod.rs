//! Feature-focused `impl App` submodules split out of `main.rs`.

pub(crate) mod ai_actions;
mod ai_ask_actions;
pub(crate) mod auto_fetch;
pub(crate) mod branch_cleanup;
pub(crate) mod ai_merge_actions;
mod dialog_actions;
pub(crate) mod drafts;
pub(crate) mod file_editor;
pub(crate) mod repo_summaries;
mod gitlab_actions;
pub(crate) mod network;
mod poll;
mod tabs;
pub(crate) mod worktree_actions;

#[cfg(test)]
mod action_tests;
#[cfg(test)]
mod ai_merge_tests;
#[cfg(test)]
mod ai_action_tests;
#[cfg(test)]
mod ai_log_tests;
#[cfg(test)]
mod github_action_tests;
#[cfg(test)]
mod gitlab_action_tests;
#[cfg(test)]
mod restore_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod text_input_tests;
#[cfg(test)]
mod window_tests;
#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod draft_tests;
#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod view_tests;
#[cfg(test)]
mod confirm_tests;
#[cfg(test)]
mod mouse_tests;
#[cfg(test)]
mod worktree_tests;
#[cfg(test)]
mod workflow_tests;
#[cfg(test)]
mod navigation_tests;
#[cfg(test)]
mod panel_tests;
#[cfg(test)]
mod ui_tests;
#[cfg(test)]
mod upkeep_tests;
#[cfg(test)]
mod loss_tests;

#[cfg(test)]
mod ai_ask_tests;
