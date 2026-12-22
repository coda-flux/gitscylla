//! Feature-focused `impl App` submodules split out of `main.rs`.

mod ai_actions;
mod dialog_actions;
mod file_editor;
mod gitlab_actions;
mod poll;
mod tabs;

#[cfg(test)]
mod state_tests;
