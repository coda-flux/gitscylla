use gpui::{rgb, svg, AssetSource, Result, SharedString, Styled, Svg};
use std::borrow::Cow;

pub struct IconAssets;

impl AssetSource for IconAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "icons/gitscylla.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../assets/icon_128.png"))));
        }
        Ok(svg_data(path).map(|s| Cow::Borrowed(s.as_bytes())))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

pub fn icon(name: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(name)
        .size(crate::room(size))
        .flex_shrink_0()
        .text_color(rgb(color))
}

pub fn toast_spinner_icon(frame: usize, size: f32, color: u32) -> Svg {
    let path = match frame % 12 {
        0 => "icons/toast-spinner-0.svg",
        1 => "icons/toast-spinner-1.svg",
        2 => "icons/toast-spinner-2.svg",
        3 => "icons/toast-spinner-3.svg",
        4 => "icons/toast-spinner-4.svg",
        5 => "icons/toast-spinner-5.svg",
        6 => "icons/toast-spinner-6.svg",
        7 => "icons/toast-spinner-7.svg",
        8 => "icons/toast-spinner-8.svg",
        9 => "icons/toast-spinner-9.svg",
        10 => "icons/toast-spinner-10.svg",
        _ => "icons/toast-spinner-11.svg",
    };
    icon(path, size, color)
}

fn svg_data(path: &str) -> Option<&'static str> {
    match path {
        "icons/undo.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 14L4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/></svg>"#,
        ),
        "icons/redo.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M15 14l5-5-5-5"/><path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13"/></svg>"#,
        ),
        "icons/pull.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4v12"/><path d="M7.5 11.5L12 16l4.5-4.5"/><path d="M5 19.5h14"/></svg>"#,
        ),
        "icons/push.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 16V4"/><path d="M7.5 8.5L12 4l4.5 4.5"/><path d="M5 19.5h14"/></svg>"#,
        ),
        "icons/branch.svg" | "icons/git-branch.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="7" cy="6" r="2.2"/><circle cx="7" cy="18" r="2.2"/><circle cx="17" cy="9" r="2.2"/><path d="M7 8.2v7.6"/><path d="M17 11.2c0 3.2-3 4.8-10 4.8"/></svg>"#,
        ),
        "icons/file.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M13.5 3.5H7a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9z"/><path d="M13.5 3.5V9H19"/></svg>"#,
        ),
        "icons/stash.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3.5v10"/><path d="M8.5 10L12 13.5 15.5 10"/><path d="M4 14v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"/></svg>"#,
        ),
        "icons/pop.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 13.5v-10"/><path d="M8.5 7L12 3.5 15.5 7"/><path d="M4 14v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"/></svg>"#,
        ),
        "icons/terminal.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 7l5 5-5 5"/><path d="M12.5 17H19"/></svg>"#,
        ),
        "icons/actions.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16"/><path d="M4 12h16"/><path d="M4 17h16"/><circle cx="9" cy="7" r="1.8" fill="currentColor"/><circle cx="15" cy="12" r="1.8" fill="currentColor"/><circle cx="11" cy="17" r="1.8" fill="currentColor"/></svg>"#,
        ),
        "icons/search.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="6.5"/><path d="M16 16l4.2 4.2"/></svg>"#,
        ),
        "icons/folder.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 6.5a2 2 0 0 1 2-2h4.2l2 2.2h6.8a2 2 0 0 1 2 2v8.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/></svg>"#,
        ),
        "icons/launchpad.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l2.6 5.4L20 11l-5.4 2.6L12 19l-2.6-5.4L4 11l5.4-2.6z"/></svg>"#,
        ),
        "icons/settings.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>"#,
        ),
        "icons/trash.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16"/><path d="M9 7V4.5h6V7"/><path d="M6.5 7l1 12.5a1.5 1.5 0 0 0 1.5 1.5h6a1.5 1.5 0 0 0 1.5-1.5L17.5 7"/></svg>"#,
        ),
        "icons/list.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M8 6h12M8 12h12M8 18h12"/><circle cx="4.5" cy="6" r="1" fill="currentColor"/><circle cx="4.5" cy="12" r="1" fill="currentColor"/><circle cx="4.5" cy="18" r="1" fill="currentColor"/></svg>"#,
        ),
        "icons/sparkle.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3.5l2.2 6.3 6.3 2.2-6.3 2.2L12 20.5l-2.2-6.3L3.5 12l6.3-2.2z"/></svg>"#,
        ),
        "icons/keyboard.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="5.5" width="19" height="13" rx="2"/><path d="M6.5 9.5h1M10.5 9.5h1M14.5 9.5h1M17.5 9.5h.5M6.5 13h1M10.5 13h3M16.5 13h1M8 16h8"/></svg>"#,
        ),
        "icons/laptop.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="5" width="16" height="11" rx="1.8"/><path d="M2 19h20"/></svg>"#,
        ),
        "icons/cloud.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6.5 18.5h11a4 4 0 0 0 .7-7.9A5.5 5.5 0 0 0 7.5 9a3.8 3.8 0 0 0-1 9.5z"/></svg>"#,
        ),
        "icons/tag.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12.5 3.5H5.5a2 2 0 0 0-2 2v7l8.5 8.5a2 2 0 0 0 2.8 0l5.7-5.7a2 2 0 0 0 0-2.8z"/><circle cx="8" cy="8" r="1.2" fill="currentColor"/></svg>"#,
        ),
        "icons/worktree.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="7" height="6" rx="1.2"/><rect x="14" y="4" width="7" height="6" rx="1.2"/><rect x="8.5" y="14" width="7" height="6" rx="1.2"/><path d="M6.5 10v2h11v-2M12 12v2"/></svg>"#,
        ),
        "icons/caret-down.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M7 10l5 5 5-5z"/></svg>"#,
        ),
        "icons/chevron-down.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 9l6 6 6-6"/></svg>"#,
        ),
        "icons/chevron-right.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg>"#,
        ),
        "icons/chevron-left.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 6l-6 6 6 6"/></svg>"#,
        ),
        "icons/commit.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3.6"/><path d="M2.5 12h5.9M15.6 12h5.9"/></svg>"#,
        ),
        "icons/tree.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 5h6v4H4zM14 10h6v4h-6zM14 16h6v4h-6z"/><path d="M7 9v9h7M7 12h7"/></svg>"#,
        ),
        "icons/user.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="8" r="4"/><path d="M4.5 20a7.5 7.5 0 0 1 15 0"/></svg>"#,
        ),
        "icons/key.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="14" r="4.5"/><path d="M11.3 10.7L20 2M17 5l2.5 2.5M14.5 7.5l2 2"/></svg>"#,
        ),
        "icons/wrench.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"/></svg>"#,
        ),
        "icons/palette.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a9 9 0 1 0 0 18h1.2a2.2 2.2 0 0 0 1.6-3.7 1.8 1.8 0 0 1 1.3-3h2.4A3.5 3.5 0 0 0 21 10.8 8.8 8.8 0 0 0 12 3z"/><circle cx="7.5" cy="10.5" r="1" fill="currentColor"/><circle cx="11" cy="7.5" r="1" fill="currentColor"/><circle cx="15.5" cy="8.5" r="1" fill="currentColor"/></svg>"#,
        ),
        "icons/shield.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l7 3v5c0 4.6-3 8.4-7 10-4-1.6-7-5.4-7-10V6l7-3z"/><path d="M9.5 12l1.8 1.8 3.5-3.8"/></svg>"#,
        ),
        "icons/code.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M8 7l-5 5 5 5M16 7l5 5-5 5M14 4l-4 16"/></svg>"#,
        ),
        "icons/toast-success.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"/><path d="M8 12.3l2.6 2.6 5.4-5.6"/></svg>"#,
        ),
        "icons/toast-error.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"/><path d="M15 9l-6 6M9 9l6 6"/></svg>"#,
        ),
        "icons/toast-info.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"/><path d="M12 11.5v5"/><circle cx="12" cy="8" r="0.8" fill="currentColor"/></svg>"#,
        ),
        "icons/toast-spinner-0.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(0 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-1.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(30 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-2.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(60 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-3.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(90 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-4.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(120 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-5.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(150 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-6.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(180 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-7.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(210 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-8.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(240 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-9.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(270 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-10.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(300 18 18)"/></g></svg>"#,
        ),
        "icons/toast-spinner-11.svg" => Some(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 38 38" fill="none" stroke="currentColor"><g stroke-width="4" transform="translate(1 1)"><circle cx="18" cy="18" r="16" stroke-opacity="0.4"/><path d="M34 18c0-8.84-7.16-16-16-16" stroke-linecap="round" transform="rotate(330 18 18)"/></g></svg>"#,
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(dir: &std::path::Path, names: &mut std::collections::BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(&path, names);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                for rest in text.split("\"icons/").skip(1) {
                    let name = rest.split('"').next().unwrap();
                    if name.ends_with(".svg") || name.ends_with(".png") {
                        names.insert(format!("icons/{name}"));
                    }
                }
            }
        }
    }

    #[test]
    fn every_icon_named_in_the_code_exists() {
        let mut names = std::collections::BTreeSet::new();
        collect(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut names);
        assert!(names.len() > 20);
        names.retain(|name| IconAssets.load(name).unwrap().is_none_or(|data| data.is_empty()));
        assert!(names.is_empty(), "missing icons: {names:?}");
        assert!(IconAssets.load("missing").unwrap().is_none());
    }
}
