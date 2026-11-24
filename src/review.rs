use crate::workspace::{column, label, row, BACKGROUND, BORDER, MUTED, PANEL, TEAL, TEXT};
use gpui::{
    div, point, prelude::*, px, rgb, size, App, Bounds, ClipboardItem, Context, FocusHandle,
    FontStyle, FontWeight, HighlightStyle, KeyDownEvent, ScrollHandle, StrikethroughStyle,
    StyledText, TitlebarOptions, UnderlineStyle, Window, WindowBounds, WindowOptions,
};
use std::ops::Range;

struct Review {
    content: ReviewContent,
    focus: FocusHandle,
}

struct ReviewContent {
    text: String,
    blocks: Vec<MdBlock>,
    scroll: ScrollHandle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MdBlock {
    Heading { level: u8, text: String },
    CodeBlock { lang: String, code: String },
    BulletItem { indent: usize, text: String },
    TaskItem { indent: usize, checked: bool, text: String },
    NumberedItem { indent: usize, number: String, text: String },
    Table { headers: Vec<String>, rows: Vec<Vec<String>> },
    Blockquote { text: String },
    HorizontalRule,
    Paragraph { text: String },
}

pub(crate) fn show(title: &str, text: &str, cx: &mut App) -> gpui::Result<()> {
    if let Some(handle) = cx
        .windows()
        .iter()
        .find_map(|window| window.downcast::<Review>())
    {
        return handle.update(cx, |review, window, cx| {
            review.content.replace_text(text);
            window.set_window_title(title);
            window.activate_window();
            cx.notify();
        });
    }

    let bounds = Bounds::centered(None, size(px(680.), px(520.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(360.), px(240.))),
            is_resizable: true,
            titlebar: Some(TitlebarOptions {
                title: Some(title.to_owned().into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            show: false,
            ..Default::default()
        },
        |window, cx| {
            window.defer(cx, |window, cx| {
                #[cfg(target_os = "macos")]
                window.restore_and_save_window_frame("GitScyllaReview", cx);
                window.activate_window();
            });

            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window);
                Review {
                    content: ReviewContent::new(text),
                    focus,
                }
            })
        },
    )?;
    Ok(())
}

pub(crate) fn with_workspace_fallback(
    result: gpui::Result<()>,
    text: &str,
    show_dialog: impl FnOnce(&str),
) {
    if result.is_err() {
        show_dialog(text);
    }
}

impl ReviewContent {
    fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            blocks: parse_markdown_blocks(text),
            scroll: ScrollHandle::new(),
        }
    }

    fn replace_text(&mut self, text: &str) {
        self.text = text.into();
        self.blocks = parse_markdown_blocks(text);
        self.scroll.set_offset(point(px(0.), px(0.)));
    }
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let chars: Vec<char> = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    chars.len() >= 3
        && (chars.iter().all(|&c| c == '-')
            || chars.iter().all(|&c| c == '*')
            || chars.iter().all(|&c| c == '_'))
}

fn parse_heading(trimmed: &str) -> Option<(u8, String)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if let Some(body) = rest.strip_prefix(' ') {
            return Some((hashes as u8, body.trim().to_string()));
        }
    }
    None
}

fn parse_bullet_item(line: &str) -> Option<(usize, String)> {
    let leading = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let rest = &line[leading..];
    for prefix in ["- ", "* ", "+ "] {
        if let Some(body) = rest.strip_prefix(prefix) {
            return Some((leading / 2, body.trim_end().to_string()));
        }
    }
    None
}

fn parse_numbered_item(line: &str) -> Option<(usize, String, String)> {
    let leading = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let rest = &line[leading..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 {
        let after = &rest[digits..];
        if let Some(body) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") ")) {
            return Some((
                leading / 2,
                rest[..digits].to_string(),
                body.trim_end().to_string(),
            ));
        }
    }
    None
}

fn parse_task_item(line: &str) -> Option<(usize, bool, String)> {
    let (indent, text) = parse_bullet_item(line)?;
    if let Some(rest) = text.strip_prefix("[ ] ") {
        return Some((indent, false, rest.to_string()));
    }
    if let Some(rest) = text.strip_prefix("[x] ").or_else(|| text.strip_prefix("[X] ")) {
        return Some((indent, true, rest.to_string()));
    }
    None
}

fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner.split('|').map(|c| c.trim().to_string()).collect()
}

fn is_table_separator(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.contains('|') || !trimmed.contains('-') {
        return false;
    }
    let cells = split_table_row(trimmed);
    !cells.is_empty()
        && cells.iter().all(|c| {
            let s = c.trim_matches(':');
            !s.is_empty() && s.chars().all(|ch| ch == '-')
        })
}

fn normalize_gitlab_html(input: &str) -> String {
    let mut s = input.replace("\r\n", "\n").replace('\r', "\n");
    for br in ["<br />", "<br/>", "<br>", "<BR />", "<BR/>", "<BR>"] {
        s = s.replace(br, "\n\n");
    }
    for (open, close, md) in [
        ("<strong>", "</strong>", "**"),
        ("<b>", "</b>", "**"),
        ("<em>", "</em>", "*"),
        ("<i>", "</i>", "*"),
        ("<code>", "</code>", "`"),
        ("<del>", "</del>", "~~"),
    ] {
        s = s.replace(open, md).replace(close, md);
    }
    for strip_tag in [
        "<details>",
        "</details>",
        "<details open>",
        "<sub>",
        "</sub>",
        "<sup>",
        "</sup>",
        "<p>",
        "</p>",
    ] {
        s = s.replace(strip_tag, "\n");
    }
    // Convert `<summary>Title</summary>` into a bold line.
    while let Some(start) = s.find("<summary>") {
        let after = start + "<summary>".len();
        if let Some(end_rel) = s[after..].find("</summary>") {
            let title = s[after..after + end_rel].trim().to_string();
            let replacement = format!("\n**{title}**\n\n");
            s.replace_range(start..after + end_rel + "</summary>".len(), &replacement);
        } else {
            break;
        }
    }
    // Convert `<a href="url">label</a>` into `[label](url)`.
    while let Some(start) = s.find("<a ") {
        let Some(tag_end_rel) = s[start..].find('>') else {
            break;
        };
        let tag_end = start + tag_end_rel;
        let open_tag = &s[start..tag_end];
        let Some(close_rel) = s[tag_end + 1..].find("</a>") else {
            break;
        };
        let close_start = tag_end + 1 + close_rel;
        let link_text = s[tag_end + 1..close_start].trim().to_string();
        let href = open_tag
            .split("href=")
            .nth(1)
            .and_then(|rest| {
                let q = rest.chars().next()?;
                if q == '"' || q == '\'' {
                    rest[1..].split(q).next()
                } else {
                    rest.split_whitespace().next()
                }
            })
            .unwrap_or("")
            .to_string();
        let replacement = if href.is_empty() {
            link_text
        } else {
            format!("[{link_text}]({href})")
        };
        s.replace_range(start..close_start + "</a>".len(), &replacement);
    }
    s
}

fn parse_markdown_blocks(input: &str) -> Vec<MdBlock> {
    let normalized = normalize_gitlab_html(input);
    let lines: Vec<&str> = normalized.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        if let Some((fence_marker, fence_rest)) = trimmed
            .strip_prefix("```")
            .map(|r| ("```", r))
            .or_else(|| trimmed.strip_prefix("~~~").map(|r| ("~~~", r)))
        {
            let lang = fence_rest.trim().to_string();
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() {
                if lines[i].trim().starts_with(fence_marker) {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            blocks.push(MdBlock::CodeBlock {
                lang,
                code: code_lines.join("\n"),
            });
            continue;
        }

        if is_horizontal_rule(trimmed) {
            blocks.push(MdBlock::HorizontalRule);
            i += 1;
            continue;
        }

        if let Some((level, text)) = parse_heading(trimmed) {
            blocks.push(MdBlock::Heading { level, text });
            i += 1;
            continue;
        }

        if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1]) {
            let headers = split_table_row(trimmed);
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() {
                let row_line = lines[i].trim();
                if row_line.is_empty() || !row_line.contains('|') {
                    break;
                }
                rows.push(split_table_row(row_line));
                i += 1;
            }
            blocks.push(MdBlock::Table { headers, rows });
            continue;
        }

        if trimmed.starts_with('>') {
            let mut quote_lines = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                if let Some(rest) = t.strip_prefix('>') {
                    quote_lines.push(rest.strip_prefix(' ').unwrap_or(rest));
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MdBlock::Blockquote {
                text: quote_lines.join("\n"),
            });
            continue;
        }

        if let Some((indent, checked, text)) = parse_task_item(line) {
            blocks.push(MdBlock::TaskItem {
                indent,
                checked,
                text,
            });
            i += 1;
            continue;
        }

        if let Some((indent, text)) = parse_bullet_item(line) {
            blocks.push(MdBlock::BulletItem { indent, text });
            i += 1;
            continue;
        }

        if let Some((indent, number, text)) = parse_numbered_item(line) {
            blocks.push(MdBlock::NumberedItem {
                indent,
                number,
                text,
            });
            i += 1;
            continue;
        }

        let mut para_lines = vec![line.trim_end()];
        i += 1;
        while i < lines.len() {
            let next = lines[i];
            let next_trimmed = next.trim();
            if next_trimmed.is_empty()
                || next_trimmed.starts_with("```")
                || next_trimmed.starts_with("~~~")
                || is_horizontal_rule(next_trimmed)
                || parse_heading(next_trimmed).is_some()
                || (next_trimmed.contains('|')
                    && i + 1 < lines.len()
                    && is_table_separator(lines[i + 1]))
                || next_trimmed.starts_with('>')
                || parse_bullet_item(next).is_some()
                || parse_numbered_item(next).is_some()
            {
                break;
            }
            para_lines.push(next.trim_end());
            i += 1;
        }
        blocks.push(MdBlock::Paragraph {
            text: para_lines.join(" "),
        });
    }

    blocks
}

fn parse_inline_markdown(input: &str) -> (String, Vec<(Range<usize>, HighlightStyle)>) {
    let mut plain = String::with_capacity(input.len());
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        // Inline code: `...`
        if bytes[i] == b'`' {
            if let Some(end_rel) = input[i + 1..].find('`') {
                let code = &input[i + 1..i + 1 + end_rel];
                let start = plain.len();
                plain.push_str(code);
                let end = plain.len();
                if start < end {
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            color: Some(rgb(0x8be9fd).into()),
                            background_color: Some(rgb(0x28303e).into()),
                            ..Default::default()
                        },
                    ));
                }
                i += end_rel + 2;
                continue;
            }
        }

        // Bold: **...** or __...__
        if i + 1 < len && ((bytes[i] == b'*' && bytes[i + 1] == b'*') || (bytes[i] == b'_' && bytes[i + 1] == b'_')) {
            let delim = &input[i..i + 2];
            if let Some(end_rel) = input[i + 2..].find(delim) {
                if end_rel > 0 {
                    let inner = &input[i + 2..i + 2 + end_rel];
                    let start = plain.len();
                    plain.push_str(inner);
                    let end = plain.len();
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            color: Some(rgb(0xf4f7fb).into()),
                            font_weight: Some(FontWeight::BOLD),
                            ..Default::default()
                        },
                    ));
                    i += end_rel + 4;
                    continue;
                }
            }
        }

        // Strikethrough: ~~...~~
        if i + 1 < len && bytes[i] == b'~' && bytes[i + 1] == b'~' {
            if let Some(end_rel) = input[i + 2..].find("~~") {
                if end_rel > 0 {
                    let inner = &input[i + 2..i + 2 + end_rel];
                    let start = plain.len();
                    plain.push_str(inner);
                    let end = plain.len();
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            color: Some(rgb(MUTED).into()),
                            strikethrough: Some(StrikethroughStyle {
                                thickness: px(1.),
                                color: Some(rgb(MUTED).into()),
                            }),
                            ..Default::default()
                        },
                    ));
                    i += end_rel + 4;
                    continue;
                }
            }
        }

        // Image: ![alt](url)
        if i + 1 < len && bytes[i] == b'!' && bytes[i + 1] == b'[' {
            if let Some(close_bracket) = input[i + 2..].find("](") {
                let after_open = i + 2 + close_bracket + 2;
                if let Some(close_paren) = input[after_open..].find(')') {
                    let alt_text = input[i + 2..i + 2 + close_bracket].trim();
                    let display = if alt_text.is_empty() {
                        "[Image]".to_string()
                    } else {
                        format!("[Image: {alt_text}]")
                    };
                    let start = plain.len();
                    plain.push_str(&display);
                    let end = plain.len();
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            color: Some(rgb(MUTED).into()),
                            font_style: Some(FontStyle::Italic),
                            ..Default::default()
                        },
                    ));
                    i = after_open + close_paren + 1;
                    continue;
                }
            }
        }

        // Link: [label](url)
        if bytes[i] == b'[' {
            if let Some(close_bracket) = input[i + 1..].find("](") {
                let after_open = i + 1 + close_bracket + 2;
                if let Some(close_paren) = input[after_open..].find(')') {
                    let label_text = &input[i + 1..i + 1 + close_bracket];
                    let start = plain.len();
                    plain.push_str(label_text);
                    let end = plain.len();
                    if start < end {
                        highlights.push((
                            start..end,
                            HighlightStyle {
                                color: Some(rgb(0x6cb6ff).into()),
                                underline: Some(UnderlineStyle {
                                    thickness: px(1.),
                                    color: Some(rgb(0x6cb6ff).into()),
                                    wavy: false,
                                }),
                                ..Default::default()
                            },
                        ));
                    }
                    i = after_open + close_paren + 1;
                    continue;
                }
            }
        }

        // Bold + Italic: ***...***
        if i + 2 < len && bytes[i] == b'*' && bytes[i + 1] == b'*' && bytes[i + 2] == b'*' {
            if let Some(end_rel) = input[i + 3..].find("***") {
                if end_rel > 0 {
                    let inner = &input[i + 3..i + 3 + end_rel];
                    let start = plain.len();
                    plain.push_str(inner);
                    let end = plain.len();
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            color: Some(rgb(0xf4f7fb).into()),
                            font_weight: Some(FontWeight::BOLD),
                            font_style: Some(FontStyle::Italic),
                            ..Default::default()
                        },
                    ));
                    i += end_rel + 6;
                    continue;
                }
            }
        }

        // Italic: *...*
        if bytes[i] == b'*' && (i + 1 >= len || bytes[i + 1] != b'*') {
            if let Some(end_rel) = input[i + 1..].find('*') {
                if end_rel > 0 && !input[i + 1..i + 1 + end_rel].starts_with(' ') {
                    let inner = &input[i + 1..i + 1 + end_rel];
                    let start = plain.len();
                    plain.push_str(inner);
                    let end = plain.len();
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            font_style: Some(FontStyle::Italic),
                            ..Default::default()
                        },
                    ));
                    i += end_rel + 2;
                    continue;
                }
            }
        }

        // Italic with underscores: _..._ (only on word boundaries so snake_case is preserved)
        let prev_is_word = i > 0
            && input[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric());
        if !prev_is_word && bytes[i] == b'_' && (i + 1 >= len || bytes[i + 1] != b'_') {
            if let Some(end_rel) = input[i + 1..].find('_') {
                let after_end = i + 1 + end_rel + 1;
                let next_is_word = after_end < len
                    && input[after_end..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_alphanumeric());
                if end_rel > 0
                    && !next_is_word
                    && !input[i + 1..i + 1 + end_rel].starts_with(' ')
                    && !input[i + 1..i + 1 + end_rel].ends_with(' ')
                {
                    let inner = &input[i + 1..i + 1 + end_rel];
                    let start = plain.len();
                    plain.push_str(inner);
                    let end = plain.len();
                    highlights.push((
                        start..end,
                        HighlightStyle {
                            font_style: Some(FontStyle::Italic),
                            ..Default::default()
                        },
                    ));
                    i = after_end;
                    continue;
                }
            }
        }

        // Ordinary character
        let ch = input[i..].chars().next().unwrap();
        plain.push(ch);
        i += ch.len_utf8();
    }

    (plain, highlights)
}

fn styled_markdown_text(input: &str) -> StyledText {
    let (plain, highlights) = parse_inline_markdown(input);
    StyledText::new(plain).with_highlights(highlights)
}

pub(crate) fn render_markdown(text: &str) -> gpui::Div {
    let blocks = parse_markdown_blocks(text);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1p5()
        .text_size(px(12.5))
        .children(blocks.iter().map(render_markdown_block))
}

fn render_markdown_block(block: &MdBlock) -> gpui::AnyElement {
    match block {
        MdBlock::Heading { level, text } => {
            let (size_px, top_pad, divider) = match level {
                1 => (18.0, 6.0, true),
                2 => (15.5, 5.0, true),
                3 => (14.0, 4.0, false),
                _ => (13.0, 3.0, false),
            };
            let mut el = div()
                .pt(px(top_pad))
                .pb(px(if divider { 4. } else { 1. }))
                .text_size(px(size_px))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(0xf4f7fb))
                .child(styled_markdown_text(text));
            if divider {
                el = el.border_b_1().border_color(rgb(BORDER));
            }
            el.into_any_element()
        }
        MdBlock::CodeBlock { lang, code } => {
            let is_diff = lang.eq_ignore_ascii_case("diff") || lang.eq_ignore_ascii_case("patch");
            let display_lang = if lang.to_ascii_lowercase().starts_with("suggestion") {
                "Suggested change".to_string()
            } else {
                lang.clone()
            };
            column()
                .w_full()
                .rounded_md()
                .bg(rgb(0x161a21))
                .border_1()
                .border_color(rgb(BORDER))
                .overflow_hidden()
                .when(!display_lang.is_empty(), |col| {
                    col.child(
                        div()
                            .px_3()
                            .py_1()
                            .bg(rgb(0x1e242e))
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .child(display_lang),
                    )
                })
                .child(if is_diff {
                    column()
                        .w_full()
                        .py_2()
                        .font_family("Menlo")
                        .text_size(px(12.))
                        .children(code.lines().map(|line| {
                            let (fg, bg) = if line.starts_with("@@") {
                                (TEAL, Some(0x1e2938))
                            } else if line.starts_with("+++")
                                || line.starts_with("---")
                                || line.starts_with("diff --git")
                            {
                                (0x9aa7bc, None)
                            } else if line.starts_with('+') {
                                (0x8de8a8, Some(0x1b3326))
                            } else if line.starts_with('-') {
                                (0xf59a9a, Some(0x382024))
                            } else {
                                (0xdbe3ee, None)
                            };
                            let mut row_div = div()
                                .w_full()
                                .px_3()
                                .text_color(rgb(fg))
                                .child(if line.is_empty() {
                                    " ".to_string()
                                } else {
                                    line.to_string()
                                });
                            if let Some(bg_hex) = bg {
                                row_div = row_div.bg(rgb(bg_hex));
                            }
                            row_div
                        }))
                        .into_any_element()
                } else {
                    div()
                        .p_3()
                        .font_family("Menlo")
                        .text_size(px(12.))
                        .text_color(rgb(0xdbe3ee))
                        .child(code.clone())
                        .into_any_element()
                })
                .into_any_element()
        }
        MdBlock::BulletItem { indent, text } => row()
            .w_full()
            .min_w_0()
            .items_start()
            .pl(px((*indent as f32) * 16.0))
            .gap_2()
            .child(label("•", TEAL).flex_shrink_0())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(rgb(TEXT))
                    .child(styled_markdown_text(text)),
            )
            .into_any_element(),
        MdBlock::TaskItem {
            indent,
            checked,
            text,
        } => row()
            .w_full()
            .min_w_0()
            .items_start()
            .pl(px((*indent as f32) * 16.0))
            .gap_2()
            .child(
                label(
                    if *checked { "☑" } else { "☐" },
                    if *checked { 0x8de8a8 } else { MUTED },
                )
                .flex_shrink_0(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(rgb(if *checked { MUTED } else { TEXT }))
                    .child(styled_markdown_text(text)),
            )
            .into_any_element(),
        MdBlock::Table { headers, rows } => column()
            .w_full()
            .rounded_md()
            .bg(rgb(0x181c23))
            .border_1()
            .border_color(rgb(BORDER))
            .overflow_hidden()
            .child(
                row()
                    .w_full()
                    .bg(rgb(0x212733))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .children(headers.iter().map(|h| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2p5()
                            .py_1p5()
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(12.))
                            .text_color(rgb(0xf4f7fb))
                            .child(styled_markdown_text(h))
                    })),
            )
            .children(rows.iter().enumerate().map(|(ri, r)| {
                let col_count = headers.len().max(r.len());
                row()
                    .w_full()
                    .when(ri > 0, |el| el.border_t_1().border_color(rgb(0x272d38)))
                    .children((0..col_count).map(|ci| {
                        let cell = r.get(ci).map(String::as_str).unwrap_or("");
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2p5()
                            .py_1p5()
                            .text_size(px(12.))
                            .text_color(rgb(TEXT))
                            .child(styled_markdown_text(cell))
                    }))
            }))
            .into_any_element(),
        MdBlock::NumberedItem {
            indent,
            number,
            text,
        } => row()
            .items_start()
            .pl(px((*indent as f32) * 16.0))
            .gap_2()
            .child(label(format!("{number}."), TEAL).flex_shrink_0())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(rgb(TEXT))
                    .child(styled_markdown_text(text)),
            )
            .into_any_element(),
        MdBlock::Blockquote { text } => div()
            .w_full()
            .pl_3()
            .pr_2()
            .py_1p5()
            .border_l_2()
            .border_color(rgb(TEAL))
            .bg(rgb(0x1e2530))
            .rounded_r_sm()
            .text_color(rgb(0xc5cedb))
            .child(styled_markdown_text(text))
            .into_any_element(),
        MdBlock::HorizontalRule => div()
            .w_full()
            .h(px(1.))
            .my_1()
            .bg(rgb(BORDER))
            .into_any_element(),
        MdBlock::Paragraph { text } => div()
            .w_full()
            .text_color(rgb(TEXT))
            .child(styled_markdown_text(text))
            .into_any_element(),
    }
}

impl Review {
    fn copy(&self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.content.text.clone()));
    }

    fn keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        match key.key.as_str() {
            "escape" => window.remove_window(),
            "w" if key.modifiers.platform => window.remove_window(),
            "c" if key.modifiers.platform || key.modifiers.control => self.copy(cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Review {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        column()
            .size_full()
            .bg(rgb(PANEL))
            .text_color(rgb(TEXT))
            .text_size(px(13.))
            .p_4()
            .gap_3()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::keys))
            .child(
                div()
                    .id("review-message")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.content.scroll)
                    .bg(rgb(BACKGROUND))
                    .p_4()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(
                        column()
                            .w_full()
                            .gap_2()
                            .children(self.content.blocks.iter().map(render_markdown_block)),
                    ),
            )
            .child(
                row()
                    .justify_end()
                    .gap_2()
                    .children([("Copy", false), ("Close", true)].map(|(text, close)| {
                        label(text, TEXT)
                            .id(text)
                            .px_3()
                            .py_1()
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(BORDER)))
                            .on_click(cx.listener(move |review, _, window, cx| {
                                if close {
                                    window.remove_window();
                                } else {
                                    review.copy(cx);
                                }
                            }))
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_window_creation_displays_the_full_review_in_the_workspace() {
        let text = "Staged changes\n\nFirst finding";
        let mut dialog_text = None;
        with_workspace_fallback(
            Err(std::io::Error::other("window creation failed").into()),
            text,
            |text| dialog_text = Some(text.to_owned()),
        );
        assert_eq!(dialog_text.as_deref(), Some(text));
        with_workspace_fallback(Ok(()), text, |_| panic!("window was opened"));
    }

    #[test]
    fn replacing_a_scrolled_review_returns_to_the_top() {
        let mut content = ReviewContent::new(&"First review\n".repeat(100));
        content.scroll.set_offset(point(px(0.), px(-300.)));
        let replacement = "Second review\n".repeat(100);

        content.replace_text(&replacement);

        assert_eq!(content.text, replacement);
        assert_eq!(content.scroll.offset(), point(px(0.), px(0.)));
    }

    #[test]
    fn parses_markdown_blocks_and_inline_styles() {
        let md = "# Summary\n\n- **Bold** and `code`\n1. First item\n\n> Quoted note\n\n```rust\nfn main() {}\n```\n\n---\n\nSee [docs](https://example.com) and *italic* ~~old~~.";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(
            blocks,
            vec![
                MdBlock::Heading {
                    level: 1,
                    text: "Summary".into(),
                },
                MdBlock::BulletItem {
                    indent: 0,
                    text: "**Bold** and `code`".into(),
                },
                MdBlock::NumberedItem {
                    indent: 0,
                    number: "1".into(),
                    text: "First item".into(),
                },
                MdBlock::Blockquote {
                    text: "Quoted note".into(),
                },
                MdBlock::CodeBlock {
                    lang: "rust".into(),
                    code: "fn main() {}".into(),
                },
                MdBlock::HorizontalRule,
                MdBlock::Paragraph {
                    text: "See [docs](https://example.com) and *italic* ~~old~~.".into(),
                },
            ]
        );
        let (plain, highlights) =
            parse_inline_markdown("See [docs](https://example.com) with **bold**, `code`, *ital*, ~~del~~");
        assert_eq!(plain, "See docs with bold, code, ital, del");
        assert_eq!(highlights.len(), 5);
    }

    #[test]
    fn parses_gitlab_tables_tasks_html_and_underscore_italics() {
        let md = "\
<details><summary>Details</summary><br>Check <a href=\"https://gitlab.com\">GitLab</a></details>\r\n\
\r\n\
- [x] Done item\r\n\
- [ ] Todo item\r\n\
\r\n\
| Check | Status |\r\n\
| --- | :---: |\r\n\
| Build | Passed |\r\n\
\r\n\
~~~suggestion:-0+0\r\n\
let x = 1;\r\n\
~~~\r\n";
        let blocks = parse_markdown_blocks(md);
        assert!(blocks.iter().any(|b| matches!(
            b,
            MdBlock::TaskItem { checked: true, text, .. } if text == "Done item"
        )));
        assert!(blocks.iter().any(|b| matches!(
            b,
            MdBlock::TaskItem { checked: false, text, .. } if text == "Todo item"
        )));
        assert!(blocks.iter().any(|b| matches!(
            b,
            MdBlock::Table { headers, rows }
                if headers == &vec!["Check".to_string(), "Status".to_string()]
                && rows.len() == 1
                && rows[0] == vec!["Build".to_string(), "Passed".to_string()]
        )));
        assert!(blocks.iter().any(|b| matches!(
            b,
            MdBlock::CodeBlock { lang, code } if lang == "suggestion:-0+0" && code == "let x = 1;"
        )));

        let (plain, highlights) =
            parse_inline_markdown("Keep snake_case_var and _italic_ plus ![shot](a.png)");
        assert_eq!(plain, "Keep snake_case_var and italic plus [Image: shot]");
        assert_eq!(highlights.len(), 2);
    }
}
