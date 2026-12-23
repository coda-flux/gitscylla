use crate::workspace::{column, label, row, BACKGROUND, BORDER, MUTED, PANEL, TEAL, TEXT};
use gpui::{
    div, point, prelude::*, px, rgb, size, App, Bounds, ClipboardItem, Context, FocusHandle,
    FontStyle, FontWeight, HighlightStyle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, ScrollHandle, StrikethroughStyle, StyledText, TextLayout,
    TitlebarOptions, UnderlineStyle, Window, WindowBounds, WindowOptions,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

struct SegmentLayout {
    text: String,
    layout: TextLayout,
    separator: &'static str,
}

struct SelectionRenderCtx {
    selection: Option<((usize, usize), (usize, usize))>,
    segments: Rc<RefCell<Vec<SegmentLayout>>>,
}

struct Review {
    content: ReviewContent,
    focus: FocusHandle,
    selection: Option<((usize, usize), (usize, usize))>,
    dragging: bool,
    segments: Rc<RefCell<Vec<SegmentLayout>>>,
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
            review.selection = None;
            review.dragging = false;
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
            window.defer(cx, |window, _cx| {
                #[cfg(target_os = "macos")]
                window.restore_and_save_window_frame("GitScyllaReview", _cx);
                window.activate_window();
            });

            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window);
                Review {
                    content: ReviewContent::new(text),
                    focus,
                    selection: None,
                    dragging: false,
                    segments: Rc::new(RefCell::new(Vec::new())),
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

fn extract_html_attr(tag: &str, attr: &str) -> String {
    let needle = format!("{attr}=");
    let lower = tag.to_ascii_lowercase();
    let Some(pos) = lower.find(&needle) else {
        return String::new();
    };
    let rest = &tag[pos + needle.len()..];
    let Some(first) = rest.chars().next() else {
        return String::new();
    };
    if first == '"' || first == '\'' {
        rest[1..].split(first).next().unwrap_or("").to_string()
    } else {
        rest.split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches('/')
            .to_string()
    }
}

fn extract_markdown_image_label(raw_alt: &str, url_and_title: &str) -> String {
    let alt = raw_alt.trim();
    if !alt.is_empty() {
        return alt.to_string();
    }
    let trimmed = url_and_title.trim();
    for quote in ['\'', '"'] {
        if let Some(end_q) = trimmed.rfind(quote) {
            if let Some(start_q) = trimmed[..end_q].rfind(quote) {
                let title = trimmed[start_q + 1..end_q].trim();
                if !title.is_empty() {
                    return title.to_string();
                }
            }
        }
    }
    String::new()
}

fn find_matching_paren(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                if depth == 0 {
                    return Some(idx);
                }
                depth -= 1;
            }
            '\n' => return None,
            _ => {}
        }
    }
    None
}

fn find_matching_bracket(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                if depth == 0 {
                    return Some(idx);
                }
                depth -= 1;
            }
            '\n' => return None,
            _ => {}
        }
    }
    None
}

/// Strips markdown image syntax inside a link label (e.g. `![](icon) 0 New issues` -> `0 New issues`).
fn clean_link_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        if i + 1 < len && bytes[i] == b'!' && bytes[i + 1] == b'[' {
            if let Some(close_bracket) = raw[i + 2..].find("](") {
                let raw_alt = &raw[i + 2..i + 2 + close_bracket];
                if !raw_alt.contains(']') && !raw_alt.contains('\n') {
                    let after_open = i + 2 + close_bracket + 2;
                    if let Some(close_paren) = find_matching_paren(&raw[after_open..]) {
                        let label = extract_markdown_image_label(
                            raw_alt,
                            &raw[after_open..after_open + close_paren],
                        );
                        if !label.is_empty() {
                            if !out.is_empty() && !out.ends_with(' ') {
                                out.push(' ');
                            }
                            out.push_str(&label);
                        }
                        i = after_open + close_paren + 1;
                        continue;
                    }
                }
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize_gitlab_html(input: &str) -> String {
    let mut s = input.replace("\r\n", "\n").replace('\r', "\n");
    // Strip HTML comments (e.g. SonarQube/bot markers)
    while let Some(start) = s.find("<!--") {
        if let Some(end_rel) = s[start + 4..].find("-->") {
            s.replace_range(start..start + 4 + end_rel + 3, "");
        } else {
            break;
        }
    }
    // Convert `<img ...>` tags into markdown images `![alt](src)` so they are handled uniformly.
    let mut search_from = 0usize;
    while let Some(rel) = s[search_from..].to_ascii_lowercase().find("<img") {
        let start = search_from + rel;
        let Some(end_rel) = s[start..].find('>') else {
            break;
        };
        let tag = &s[start..=start + end_rel];
        let alt = extract_html_attr(tag, "alt");
        let title = extract_html_attr(tag, "title");
        let label = if !alt.is_empty() { alt } else { title };
        let src = extract_html_attr(tag, "src");
        let replacement = if label.is_empty() {
            String::new()
        } else if src.is_empty() {
            label
        } else {
            format!("![{label}]({src})")
        };
        s.replace_range(start..=start + end_rel, &replacement);
        search_from = start + replacement.len();
    }
    // Replace `<br>` tags: inside markdown table rows keep them inline so tables stay intact.
    let mut fixed_lines = Vec::new();
    for line in s.split('\n') {
        let br_rep = if line.trim_start().starts_with('|') {
            " · "
        } else {
            "\n\n"
        };
        let mut l = line.to_string();
        for br in ["<br />", "<br/>", "<br>", "<BR />", "<BR/>", "<BR>"] {
            l = l.replace(br, br_rep);
        }
        fixed_lines.push(l);
    }
    s = fixed_lines.join("\n");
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
    // Convert `<summary>Title</summary>` into a bold line (advancing cursor so it always terminates).
    let mut search_from = 0usize;
    while let Some(rel) = s[search_from..].find("<summary>") {
        let start = search_from + rel;
        let after = start + "<summary>".len();
        if let Some(end_rel) = s[after..].find("</summary>") {
            let title = s[after..after + end_rel].trim().to_string();
            let replacement = format!("\n**{title}**\n\n");
            s.replace_range(start..after + end_rel + "</summary>".len(), &replacement);
            search_from = start + replacement.len();
        } else {
            break;
        }
    }
    // Convert `<a href="url">label</a>` into `[label](url)` (advancing cursor so nested/malformed tags never loop).
    let mut search_from = 0usize;
    while let Some(rel) = s[search_from..].find("<a ") {
        let start = search_from + rel;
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
        search_from = start + replacement.len();
    }
    s
}

/// Normalize GitLab HTML tags only outside fenced code blocks so quoted HTML/Rust code stays verbatim.
fn normalize_gitlab_html_preserving_fences(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prose_buf = String::new();
    let mut active_fence: Option<&'static str> = None;

    for raw_line in input.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let trimmed = raw_line.trim();
        if let Some(marker) = active_fence {
            out.push_str(raw_line);
            out.push('\n');
            if trimmed.starts_with(marker) {
                active_fence = None;
            }
        } else if let Some(marker) = trimmed
            .starts_with("```")
            .then_some("```")
            .or_else(|| trimmed.starts_with("~~~").then_some("~~~"))
        {
            if !prose_buf.is_empty() {
                out.push_str(&normalize_gitlab_html(&prose_buf));
                prose_buf.clear();
            }
            active_fence = Some(marker);
            out.push_str(raw_line);
            out.push('\n');
        } else {
            prose_buf.push_str(raw_line);
            prose_buf.push('\n');
        }
    }
    if !prose_buf.is_empty() {
        out.push_str(&normalize_gitlab_html(&prose_buf));
    }
    out
}

fn parse_markdown_blocks(input: &str) -> Vec<MdBlock> {
    let normalized = normalize_gitlab_html_preserving_fences(input);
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

        // Bold + Italic: ***...*** (must be checked before ** so ***text*** is not split as ** + *text)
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

        // Image: ![alt](url) or ![alt](url 'title')
        if i + 1 < len && bytes[i] == b'!' && bytes[i + 1] == b'[' {
            if let Some(close_bracket) = input[i + 2..].find("](") {
                let raw_alt = &input[i + 2..i + 2 + close_bracket];
                if !raw_alt.contains(']') && !raw_alt.contains('\n') {
                    let after_open = i + 2 + close_bracket + 2;
                    if let Some(close_paren) = find_matching_paren(&input[after_open..]) {
                        let url_and_title = &input[after_open..after_open + close_paren];
                        let display = extract_markdown_image_label(raw_alt, url_and_title);
                        if !display.is_empty() {
                            let start = plain.len();
                            plain.push_str(&display);
                            let end = plain.len();
                            highlights.push((
                                start..end,
                                HighlightStyle {
                                    color: Some(rgb(TEAL).into()),
                                    font_weight: Some(FontWeight::MEDIUM),
                                    ..Default::default()
                                },
                            ));
                        }
                        i = after_open + close_paren + 1;
                        // Avoid leaving a double space after an omitted empty-alt icon.
                        if display.is_empty() && i < len && bytes[i] == b' ' && (plain.is_empty() || plain.ends_with(' ')) {
                            i += 1;
                        }
                        continue;
                    }
                }
            }
        }

        // Link (including linked images like `[![Quality Gate Passed](img)](url)` or `[![](img) Text](url)`):
        if bytes[i] == b'[' {
            if let Some(close_bracket) = find_matching_bracket(&input[i + 1..]) {
                let raw_label = &input[i + 1..i + 1 + close_bracket];
                let after_bracket = i + 1 + close_bracket + 1;
                if after_bracket < len && bytes[after_bracket] == b'(' {
                    let after_open = after_bracket + 1;
                    if let Some(close_paren) = find_matching_paren(&input[after_open..]) {
                        let label_text = clean_link_label(raw_label);
                        if !label_text.is_empty() {
                            let start = plain.len();
                            plain.push_str(&label_text);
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
                        }
                        i = after_open + close_paren + 1;
                        if label_text.is_empty() && i < len && bytes[i] == b' ' && (plain.is_empty() || plain.ends_with(' ')) {
                            i += 1;
                        }
                        continue;
                    }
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

fn apply_selection_highlight(
    base: Vec<(Range<usize>, HighlightStyle)>,
    sel: Range<usize>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if sel.start >= sel.end {
        return base;
    }
    let sel_bg = Some(rgb(0x2d5a88).into());
    let mut out: Vec<(Range<usize>, HighlightStyle)> = Vec::with_capacity(base.len() + 2);
    let mut cursor = sel.start;

    for (range, style) in base {
        if range.end <= sel.start || range.start >= sel.end {
            if range.start >= sel.end && cursor < sel.end {
                out.push((
                    cursor..sel.end,
                    HighlightStyle {
                        background_color: sel_bg,
                        ..Default::default()
                    },
                ));
                cursor = sel.end;
            }
            out.push((range, style));
            continue;
        }
        if range.start < sel.start {
            out.push((range.start..sel.start, style));
        }
        let ov_start = range.start.max(sel.start);
        let ov_end = range.end.min(sel.end);
        if cursor < ov_start {
            out.push((
                cursor..ov_start,
                HighlightStyle {
                    background_color: sel_bg,
                    ..Default::default()
                },
            ));
        }
        if ov_start < ov_end {
            let mut merged = style;
            merged.background_color = sel_bg;
            out.push((ov_start..ov_end, merged));
            cursor = ov_end;
        }
        if range.end > sel.end {
            out.push((sel.end..range.end, style));
        }
    }
    if cursor < sel.end {
        out.push((
            cursor..sel.end,
            HighlightStyle {
                background_color: sel_bg,
                ..Default::default()
            },
        ));
    }
    out.sort_by_key(|(r, _)| r.start);
    out
}

fn segment_selection_range(
    selection: Option<((usize, usize), (usize, usize))>,
    seg_id: usize,
    len: usize,
) -> Option<Range<usize>> {
    let ((s_seg, s_off), (e_seg, e_off)) = selection?;
    if seg_id < s_seg || seg_id > e_seg || len == 0 {
        return None;
    }
    let start = if seg_id == s_seg { s_off.min(len) } else { 0 };
    let end = if seg_id == e_seg { e_off.min(len) } else { len };
    (start < end).then_some(start..end)
}

fn extract_selected_text(
    segments: &[(String, &'static str)],
    start: (usize, usize),
    end: (usize, usize),
) -> String {
    if segments.is_empty() || start >= end {
        return String::new();
    }
    let (s_seg, s_off) = start;
    let (e_seg, e_off) = end;
    let last_seg = e_seg.min(segments.len() - 1);
    let mut out = String::new();
    for (idx, (text, sep)) in segments.iter().enumerate().take(last_seg + 1).skip(s_seg) {
        let from = if idx == s_seg {
            text.floor_char_boundary(s_off.min(text.len()))
        } else {
            0
        };
        let to = if idx == e_seg {
            text.floor_char_boundary(e_off.min(text.len()))
        } else {
            text.len()
        };
        if from <= to {
            out.push_str(&text[from..to]);
        }
        if idx < last_seg {
            out.push_str(sep);
        }
    }
    out
}

fn word_bounds_at(s: &str, idx: usize) -> (usize, usize) {
    if s.is_empty() {
        return (0, 0);
    }
    let idx = s.floor_char_boundary(idx.min(s.len()));
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let target_is_word = s[idx..]
        .chars()
        .next()
        .or_else(|| s[..idx].chars().next_back())
        .is_some_and(is_word);
    let start = s[..idx]
        .char_indices()
        .rev()
        .take_while(|&(_, ch)| is_word(ch) == target_is_word)
        .last()
        .map_or(idx, |(off, _)| off);
    let end = s[idx..]
        .char_indices()
        .take_while(|&(_, ch)| is_word(ch) == target_is_word)
        .last()
        .map_or(idx, |(off, ch)| idx + off + ch.len_utf8());
    (start, end)
}

fn selectable_markdown_text(
    input: &str,
    separator: &'static str,
    sel_ctx: Option<&SelectionRenderCtx>,
) -> StyledText {
    let (plain, mut highlights) = parse_inline_markdown(input);
    if let Some(ctx) = sel_ctx {
        let mut segs = ctx.segments.borrow_mut();
        let seg_id = segs.len();
        if let Some(sel_range) = segment_selection_range(ctx.selection, seg_id, plain.len()) {
            highlights = apply_selection_highlight(highlights, sel_range);
        }
        let styled = StyledText::new(plain.clone()).with_highlights(highlights);
        segs.push(SegmentLayout {
            text: plain,
            layout: styled.layout().clone(),
            separator,
        });
        styled
    } else {
        StyledText::new(plain).with_highlights(highlights)
    }
}

fn selectable_plain_text(
    plain: String,
    separator: &'static str,
    sel_ctx: Option<&SelectionRenderCtx>,
) -> StyledText {
    if let Some(ctx) = sel_ctx {
        let mut segs = ctx.segments.borrow_mut();
        let seg_id = segs.len();
        let highlights = segment_selection_range(ctx.selection, seg_id, plain.len())
            .map(|r| apply_selection_highlight(Vec::new(), r))
            .unwrap_or_default();
        let styled = StyledText::new(plain.clone()).with_highlights(highlights);
        segs.push(SegmentLayout {
            text: plain,
            layout: styled.layout().clone(),
            separator,
        });
        styled
    } else {
        StyledText::new(plain)
    }
}

pub(crate) fn render_markdown(text: &str) -> gpui::Div {
    let blocks = parse_markdown_blocks(text);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1p5()
        .text_size(crate::tpx(12.5))
        .children(
            blocks
                .iter()
                .map(|b| render_markdown_block_with_selection(b, None)),
        )
}

fn render_markdown_block_with_selection(
    block: &MdBlock,
    sel_ctx: Option<&SelectionRenderCtx>,
) -> gpui::AnyElement {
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
                .text_size(crate::tpx(size_px))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(0xf4f7fb))
                .child(selectable_markdown_text(text, "\n\n", sel_ctx));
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
                            .text_size(crate::tpx(11.))
                            .text_color(rgb(MUTED))
                            .child(display_lang),
                    )
                })
                .child(if is_diff {
                    let lines: Vec<&str> = code.lines().collect();
                    let last_idx = lines.len().saturating_sub(1);
                    column()
                        .w_full()
                        .py_2()
                        .font_family(crate::code_font())
                        .text_size(crate::tpx(12.))
                        .children(lines.into_iter().enumerate().map(|(li, line)| {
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
                            let sep = if li == last_idx { "\n\n" } else { "\n" };
                            let line_text = if line.is_empty() {
                                " ".to_string()
                            } else {
                                line.to_string()
                            };
                            let mut row_div = div()
                                .w_full()
                                .px_3()
                                .text_color(rgb(fg))
                                .child(selectable_plain_text(line_text, sep, sel_ctx));
                            if let Some(bg_hex) = bg {
                                row_div = row_div.bg(rgb(bg_hex));
                            }
                            row_div
                        }))
                        .into_any_element()
                } else {
                    div()
                        .p_3()
                        .font_family(crate::code_font())
                        .text_size(crate::tpx(12.))
                        .text_color(rgb(0xdbe3ee))
                        .child(selectable_plain_text(code.clone(), "\n\n", sel_ctx))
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
                    .child(selectable_markdown_text(text, "\n", sel_ctx)),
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
                    .child(selectable_markdown_text(text, "\n", sel_ctx)),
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
                    .children(headers.iter().enumerate().map(|(ci, h)| {
                        let sep = if ci + 1 == headers.len() { "\n" } else { "\t" };
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2p5()
                            .py_1p5()
                            .font_weight(FontWeight::BOLD)
                            .text_size(crate::tpx(12.))
                            .text_color(rgb(0xf4f7fb))
                            .child(selectable_markdown_text(h, sep, sel_ctx))
                    })),
            )
            .children(rows.iter().enumerate().map(|(ri, r)| {
                let col_count = headers.len().max(r.len());
                let is_last_row = ri + 1 == rows.len();
                row()
                    .w_full()
                    .when(ri > 0, |el| el.border_t_1().border_color(rgb(0x272d38)))
                    .children((0..col_count).map(|ci| {
                        let cell = r.get(ci).map(String::as_str).unwrap_or("");
                        let sep = if ci + 1 == col_count {
                            if is_last_row { "\n\n" } else { "\n" }
                        } else {
                            "\t"
                        };
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_2p5()
                            .py_1p5()
                            .text_size(crate::tpx(12.))
                            .text_color(rgb(TEXT))
                            .child(selectable_markdown_text(cell, sep, sel_ctx))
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
                    .child(selectable_markdown_text(text, "\n", sel_ctx)),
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
            .child(selectable_markdown_text(text, "\n\n", sel_ctx))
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
            .child(selectable_markdown_text(text, "\n\n", sel_ctx))
            .into_any_element(),
    }
}

impl Review {
    fn normalized_selection(&self) -> Option<((usize, usize), (usize, usize))> {
        let (a, b) = self.selection?;
        if a == b {
            None
        } else if a <= b {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    fn selected_text(&self) -> Option<String> {
        let (start, end) = self.normalized_selection()?;
        let segs = self.segments.borrow();
        let pairs: Vec<(String, &'static str)> = segs
            .iter()
            .map(|s| (s.text.clone(), s.separator))
            .collect();
        let text = extract_selected_text(&pairs, start, end);
        (!text.is_empty()).then_some(text)
    }

    fn hit_test(&self, pos: Point<Pixels>) -> Option<(usize, usize)> {
        let segs = self.segments.borrow();
        if segs.is_empty() {
            return None;
        }
        let mut best_idx = 0usize;
        let mut best_dist = f32::INFINITY;
        let py = f32::from(pos.y);
        let px_val = f32::from(pos.x);

        for (idx, seg) in segs.iter().enumerate() {
            let b = seg.layout.bounds();
            let top = f32::from(b.origin.y);
            let bottom = f32::from(b.origin.y + b.size.height);
            let left = f32::from(b.origin.x);
            let right = f32::from(b.origin.x + b.size.width);
            let dy = if py < top {
                top - py
            } else if py > bottom {
                py - bottom
            } else {
                0.0
            };
            let dx = if px_val < left {
                left - px_val
            } else if px_val > right {
                px_val - right
            } else {
                0.0
            };
            let dist = dy * 1000.0 + dx;
            if dist < best_dist {
                best_dist = dist;
                best_idx = idx;
            }
        }
        let seg = &segs[best_idx];
        let b = seg.layout.bounds();
        let off = if py < f32::from(b.origin.y) {
            0
        } else if py > f32::from(b.origin.y + b.size.height) {
            seg.text.len()
        } else {
            let raw_idx = match seg.layout.index_for_position(pos) {
                Ok(i) | Err(i) => i,
            };
            seg.text.floor_char_boundary(raw_idx.min(seg.text.len()))
        };
        Some((best_idx, off))
    }

    fn select_all(&mut self) {
        let segs = self.segments.borrow();
        if let Some(last) = segs.last() {
            self.selection = Some(((0, 0), (segs.len() - 1, last.text.len())));
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let text = self
            .selected_text()
            .unwrap_or_else(|| self.content.text.clone());
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        match key.key.as_str() {
            "escape" => window.remove_window(),
            "w" | "W" if key.modifiers.platform || key.modifiers.control => window.remove_window(),
            "c" | "C" if key.modifiers.platform || key.modifiers.control => self.copy(cx),
            "a" | "A" if key.modifiers.platform || key.modifiers.control => {
                self.select_all();
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Review {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let norm_sel = self.normalized_selection();
        let has_selection = norm_sel.is_some();
        self.segments.borrow_mut().clear();
        let sel_ctx = SelectionRenderCtx {
            selection: norm_sel,
            segments: self.segments.clone(),
        };
        let rendered_blocks: Vec<gpui::AnyElement> = self
            .content
            .blocks
            .iter()
            .map(|b| render_markdown_block_with_selection(b, Some(&sel_ctx)))
            .collect();

        column()
            .size_full()
            .bg(rgb(PANEL))
            .text_color(rgb(TEXT))
            .text_size(crate::tpx(crate::current_render_review_font()))
            .p_4()
            .gap_3()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::keys))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|review, _, _, cx| {
                    if review.dragging {
                        review.dragging = false;
                        cx.notify();
                    }
                }),
            )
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
                    .cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|review, event: &MouseDownEvent, window, cx| {
                            review.focus.focus(window);
                            if let Some((seg_idx, byte_off)) = review.hit_test(event.position) {
                                if event.click_count >= 3 {
                                    let seg_len = review
                                        .segments
                                        .borrow()
                                        .get(seg_idx)
                                        .map_or(0, |s| s.text.len());
                                    review.selection = Some(((seg_idx, 0), (seg_idx, seg_len)));
                                    review.dragging = false;
                                } else if event.click_count == 2 {
                                    let (ws, we) = review
                                        .segments
                                        .borrow()
                                        .get(seg_idx)
                                        .map_or((byte_off, byte_off), |s| {
                                            word_bounds_at(&s.text, byte_off)
                                        });
                                    review.selection = Some(((seg_idx, ws), (seg_idx, we)));
                                    review.dragging = false;
                                } else if event.modifiers.shift {
                                    let anchor = review
                                        .selection
                                        .map_or((seg_idx, byte_off), |(a, _)| a);
                                    review.selection = Some((anchor, (seg_idx, byte_off)));
                                    review.dragging = true;
                                } else {
                                    review.selection =
                                        Some(((seg_idx, byte_off), (seg_idx, byte_off)));
                                    review.dragging = true;
                                }
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|review, event: &MouseMoveEvent, _, cx| {
                        if !review.dragging {
                            return;
                        }
                        if event.pressed_button != Some(MouseButton::Left) {
                            review.dragging = false;
                            cx.notify();
                            return;
                        }
                        if let Some(pos_idx) = review.hit_test(event.position) {
                            let anchor = review.selection.map_or(pos_idx, |(a, _)| a);
                            if review.selection != Some((anchor, pos_idx)) {
                                review.selection = Some((anchor, pos_idx));
                                cx.notify();
                            }
                        }
                    }))
                    .child(column().w_full().gap_2().children(rendered_blocks)),
            )
            .child(
                row()
                    .justify_end()
                    .gap_2()
                    .children(
                        [
                            (if has_selection { "Copy Selection" } else { "Copy" }, false),
                            ("Close", true),
                        ]
                        .map(|(text, close)| {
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
                        }),
                    ),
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
        assert_eq!(plain, "Keep snake_case_var and italic plus shot");
        assert_eq!(highlights.len(), 2);
    }

    #[test]
    fn extracts_selected_text_across_segments_and_merges_selection_highlights() {
        let segs = vec![
            ("Summary heading".to_string(), "\n\n"),
            ("First finding details".to_string(), "\n"),
            ("Second finding".to_string(), "\n\n"),
        ];
        assert_eq!(
            extract_selected_text(&segs, (0, 8), (1, 13)),
            "heading\n\nFirst finding"
        );
        assert_eq!(extract_selected_text(&segs, (1, 6), (1, 13)), "finding");

        let (_, base) = parse_inline_markdown("See **bold** text");
        let merged = apply_selection_highlight(base, 2..10);
        // Ensure strictly sorted, non-overlapping highlight ranges covering the selection.
        for pair in merged.windows(2) {
            assert!(pair[0].0.end <= pair[1].0.start);
        }
        assert!(merged.iter().any(|(r, st)| r.start >= 2 && r.end <= 10 && st.background_color.is_some()));
    }

    #[test]
    fn parses_blockquotes_horizontal_rules_and_reversed_selection_order() {
        let md = "> Quoted note\n>\n> Second line\n\n---\n\n1. First step\n2. Second step\n";
        let blocks = parse_markdown_blocks(md);
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Blockquote { .. })));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::HorizontalRule)));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::NumberedItem { .. })));

        let segs = vec![
            ("Alpha line".to_string(), "\n"),
            ("Beta line".to_string(), "\n"),
        ];
        // Inverted range yields empty string; forward range extracts across segments
        assert_eq!(extract_selected_text(&segs, (1, 4), (0, 6)), "");
        assert_eq!(extract_selected_text(&segs, (0, 6), (1, 4)), "line\nBeta");
    }

    #[test]
    fn html_normalizer_preserves_fenced_code_avoids_loops_and_parses_bold_italic() {
        let md = "```html\n<a href=\"https://x\"><b>keep</b></a>\n```\n\n<a href=\"<a \">nested</a></a>\n";
        let blocks = parse_markdown_blocks(md);
        assert!(blocks.iter().any(|b| matches!(
            b,
            MdBlock::CodeBlock { lang, code }
                if lang == "html" && code == "<a href=\"https://x\"><b>keep</b></a>"
        )));

        let (plain, highlights) = parse_inline_markdown("See ***bold italic*** text");
        assert_eq!(plain, "See bold italic text");
        assert_eq!(highlights.len(), 1);
        assert_eq!(highlights[0].1.font_weight, Some(FontWeight::BOLD));
        assert_eq!(highlights[0].1.font_style, Some(FontStyle::Italic));
    }

    #[test]
    fn sonarqube_markdown_strips_empty_images_handles_linked_badges_and_crlf() {
        let sonar = "<!-- sonar -->\r\n[![Quality Gate Passed](https://sonar.example.com/badge.png 'Quality Gate Passed')](https://sonar.example.com/dash)\r\n\r\n![](https://sonar.example.com/icon.png) [0 New issues](https://sonar.example.com/issues)\r\n\r\n| Metric | Value |\r\n| --- | --- |\r\n| Bugs | ![](https://sonar.example.com/ok.png) 0<br/>clean |\r\n";
        let blocks = parse_markdown_blocks(sonar);
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Table { rows, .. } if rows.len() == 1)));

        let (p1, _) = parse_inline_markdown(
            "[![Quality Gate Passed](https://sonar.example.com/badge.png 'Quality Gate Passed')](https://sonar.example.com/dash)",
        );
        assert_eq!(p1, "Quality Gate Passed");
        assert!(!p1.contains("]("));

        let (p2, _) = parse_inline_markdown(
            "![](https://sonar.example.com/icon.png) [0 New issues](https://sonar.example.com/issues)",
        );
        assert_eq!(p2, "0 New issues");
        assert!(!p2.contains("!["));
    }

    #[test]
    fn random_markdown_is_parsed_with_valid_style_ranges() {
        use crate::git::patch_tests::Random;
        const PIECES: [&str; 40] = [
            "*", "**", "***", "_", "__", "~~", "`", "```", "~~~", "[", "](", ")", "(", "![", "]", "|", "|-|", "\n", "\r\n", "\n\n",
            "<img alt=", "<a href=\"", ">", "</a>", "<!--", "-->", "<br>", "<summary>", "</summary>", "\"", "'", "é", "🎉", " ",
            "word", "# ", "- [x] ", "1. ", "> ", "---",
        ];
        let mut random = Random(3);
        for _ in 0..4000 {
            let text: String = (0..random.below(30)).map(|_| PIECES[random.below(PIECES.len())]).collect();
            let check = |plain: &str, ranges: &[(Range<usize>, HighlightStyle)]| {
                let mut end = 0;
                for (range, _) in ranges {
                    assert!(range.start >= end && plain.get(range.clone()).is_some(), "{text:?} {plain:?} {range:?}");
                    end = range.end;
                }
            };
            for block in parse_markdown_blocks(&text) {
                let inner = match block {
                    MdBlock::Heading { text, .. } | MdBlock::BulletItem { text, .. } | MdBlock::TaskItem { text, .. }
                    | MdBlock::NumberedItem { text, .. } | MdBlock::Blockquote { text } | MdBlock::Paragraph { text } => vec![text],
                    MdBlock::Table { headers, rows } => headers.into_iter().chain(rows.into_iter().flatten()).collect(),
                    MdBlock::CodeBlock { .. } | MdBlock::HorizontalRule => vec![],
                };
                for inner in inner {
                    let (plain, styles) = parse_inline_markdown(&inner);
                    check(&plain, &styles);
                    let (a, b) = (random.below(plain.len() + 1), random.below(plain.len() + 1));
                    let selection = plain.floor_char_boundary(a.min(b))..plain.floor_char_boundary(a.max(b));
                    check(&plain, &apply_selection_highlight(styles, selection));
                    let (start, end) = word_bounds_at(&plain, a);
                    assert!(plain.get(start..end).is_some());
                }
            }
        }
    }
}
