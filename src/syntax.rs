use gpui::{rgb, HighlightStyle, SharedString, StyledText};
use std::ops::Range;

const KEYWORD: u32 = 0xc678dd;
const TYPE: u32 = 0xe5c07b;
const FUNCTION: u32 = 0x61afef;
const MACRO: u32 = 0x56b6c2;
const STRING: u32 = 0x98c379;
const NUMBER: u32 = 0xd19a66;
const COMMENT: u32 = 0x6c7788;
const KEY: u32 = 0xe06c75;
const OPERATOR: u32 = 0x56b6c2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HighlightState {
    #[default]
    Normal,
    TripleSingle,
    TripleDouble,
    BlockComment,
    HtmlComment,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Rust,
    Python,
    JsTs,
    CLike,
    Json,
    TomlYaml,
    Shell,
    Markup,
    Markdown,
    Sql,
    Plain,
}

fn detect_lang(path: &str) -> Lang {
    let ext = path
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "rs" => Lang::Rust,
        "py" | "pyi" => Lang::Python,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" => Lang::JsTs,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "m" | "mm" | "java" | "cs" | "go" | "swift"
        | "kt" | "kts" => Lang::CLike,
        "json" | "jsonc" => Lang::Json,
        "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" => Lang::TomlYaml,
        "sh" | "bash" | "zsh" | "fish" => Lang::Shell,
        "html" | "htm" | "xml" | "svg" | "css" | "scss" => Lang::Markup,
        "md" | "markdown" => Lang::Markdown,
        "sql" => Lang::Sql,
        _ => Lang::Plain,
    }
}

pub fn language_label(path: &str) -> &'static str {
    match detect_lang(path) {
        Lang::Rust => "Rust",
        Lang::Python => "Python",
        Lang::JsTs => "JS / TS",
        Lang::CLike => "C / C++ / Java / Go",
        Lang::Json => "JSON",
        Lang::TomlYaml => "TOML / YAML",
        Lang::Shell => "Shell",
        Lang::Markup => "HTML / CSS / XML",
        Lang::Markdown => "Markdown",
        Lang::Sql => "SQL",
        Lang::Plain => "Plain Text",
    }
}

pub fn highlight_document(text: &str, path: &str) -> Vec<(Range<usize>, u32)> {
    let lang = detect_lang(path);
    if lang == Lang::Plain || text.is_empty() {
        return Vec::new();
    }
    let mut state = HighlightState::Normal;
    let mut out: Vec<(Range<usize>, u32)> = Vec::new();
    let mut offset = 0usize;
    for chunk in text.split_inclusive('\n') {
        let line = chunk.strip_suffix('\n').unwrap_or(chunk);
        let spans = highlight_line_with_state(line, path, &mut state);
        for (r, color) in spans {
            if r.start < r.end && r.end <= line.len() {
                out.push(((offset + r.start)..(offset + r.end), color));
            }
        }
        offset += chunk.len();
    }
    out
}

pub type DocumentColors = Vec<(Range<usize>, u32)>;

/// The colours of the document drawn last, so that moving the cursor does not work them out again.
pub fn cached_document_colors(text: &str, path: &str) -> std::rc::Rc<DocumentColors> {
    type Last = Option<(String, String, std::rc::Rc<DocumentColors>)>;
    thread_local!(static LAST: std::cell::RefCell<Last> = const { std::cell::RefCell::new(None) });
    LAST.with_borrow_mut(|last| match last {
        Some((old_path, old_text, colors)) if old_path == path && old_text == text => colors.clone(),
        _ => {
            let colors = std::rc::Rc::new(highlight_document(text, path));
            *last = Some((path.into(), text.into(), colors.clone()));
            colors
        }
    })
}

pub fn merge_syntax_and_selection(
    syntax: &[(Range<usize>, u32)],
    selection: Option<Range<usize>>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let sel_style = HighlightStyle {
        color: Some(rgb(0xffffff).into()),
        background_color: Some(rgb(0x3b6396).into()),
        ..Default::default()
    };
    let Some(sel) = selection.filter(|r| r.start < r.end) else {
        return syntax
            .iter()
            .filter(|(r, _)| r.start < r.end)
            .map(|(r, c)| {
                (
                    r.clone(),
                    HighlightStyle {
                        color: Some(rgb(*c).into()),
                        ..Default::default()
                    },
                )
            })
            .collect();
    };

    let mut out: Vec<(Range<usize>, HighlightStyle)> = Vec::with_capacity(syntax.len() + 3);
    let mut sel_emitted = false;
    for (r, c) in syntax {
        if r.start >= r.end {
            continue;
        }
        let style = HighlightStyle {
            color: Some(rgb(*c).into()),
            ..Default::default()
        };
        if r.end <= sel.start {
            out.push((r.clone(), style));
        } else if r.start >= sel.end {
            if !sel_emitted {
                out.push((sel.clone(), sel_style));
                sel_emitted = true;
            }
            out.push((r.clone(), style));
        } else {
            if r.start < sel.start {
                out.push((r.start..sel.start, style));
            }
            if !sel_emitted {
                out.push((sel.clone(), sel_style));
                sel_emitted = true;
            }
            if r.end > sel.end {
                out.push((sel.end..r.end, style));
            }
        }
    }
    if !sel_emitted {
        out.push((sel, sel_style));
    }
    out
}

pub fn merge_editor_highlights(
    syntax: &[(Range<usize>, u32)],
    matches: &[Range<usize>],
    current_match: Option<Range<usize>>,
    selection: Option<Range<usize>>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if matches.is_empty() && current_match.is_none() {
        return merge_syntax_and_selection(syntax, selection);
    }
    let mut points: Vec<usize> = Vec::with_capacity((syntax.len() + matches.len() + 2) * 2);
    for (r, _) in syntax {
        if r.start < r.end {
            points.push(r.start);
            points.push(r.end);
        }
    }
    for r in matches {
        if r.start < r.end {
            points.push(r.start);
            points.push(r.end);
        }
    }
    if let Some(ref r) = current_match {
        if r.start < r.end {
            points.push(r.start);
            points.push(r.end);
        }
    }
    if let Some(ref r) = selection {
        if r.start < r.end {
            points.push(r.start);
            points.push(r.end);
        }
    }
    points.sort_unstable();
    points.dedup();
    if points.len() < 2 {
        return Vec::new();
    }

    let mut out: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let mut syn_idx = 0usize;
    let mut mat_idx = 0usize;
    for win in points.windows(2) {
        let s = win[0];
        let e = win[1];
        if s >= e {
            continue;
        }
        while syn_idx < syntax.len() && syntax[syn_idx].0.end <= s {
            syn_idx += 1;
        }
        while mat_idx < matches.len() && matches[mat_idx].end <= s {
            mat_idx += 1;
        }
        let syn_color = syntax
            .get(syn_idx)
            .filter(|(r, _)| r.start <= s && r.end >= e)
            .map(|(_, c)| *c);
        let in_match = matches
            .get(mat_idx)
            .is_some_and(|r| r.start <= s && r.end >= e);
        let in_current = current_match
            .as_ref()
            .is_some_and(|r| r.start <= s && r.end >= e);
        let in_sel = selection
            .as_ref()
            .is_some_and(|r| r.start <= s && r.end >= e);

        let style = if in_sel {
            Some(HighlightStyle {
                color: Some(rgb(0xffffff).into()),
                background_color: Some(rgb(0x3b6396).into()),
                ..Default::default()
            })
        } else if in_current {
            Some(HighlightStyle {
                color: Some(rgb(0xffffff).into()),
                background_color: Some(rgb(0x8a641c).into()),
                ..Default::default()
            })
        } else if in_match {
            Some(HighlightStyle {
                color: syn_color.map(|c| rgb(c).into()),
                background_color: Some(rgb(0x4a3b1a).into()),
                ..Default::default()
            })
        } else {
            syn_color.map(|c| HighlightStyle {
                color: Some(rgb(c).into()),
                ..Default::default()
            })
        };

        if let Some(st) = style {
            out.push((s..e, st));
        }
    }
    out
}

/// Drawing a line takes longer the longer it is, so the rest of a line is only counted.
/// Minified files often keep all their text on one line.
const MAX_SHOWN_CHARS: usize = 10_000;

/// A line as it is shown: with spaces for tabs, and without the end of a very long line.
pub fn expand_tabs(text: &str, tab_size: usize) -> String {
    let width = tab_size.clamp(1, 16);
    if text.len() <= MAX_SHOWN_CHARS && !text.contains('\t') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len().min(MAX_SHOWN_CHARS) + 40);
    let mut col = 0usize;
    for (at, ch) in text.char_indices() {
        if col >= MAX_SHOWN_CHARS {
            out.push_str(&format!(" … {} more characters", text[at..].chars().count()));
            break;
        }
        if ch == '\t' {
            let spaces = width - (col % width);
            for _ in 0..spaces {
                out.push(' ');
            }
            col += spaces;
        } else {
            out.push(ch);
            col += 1;
        }
    }
    out
}

/// The length of the longest line, as `expand_tabs` shows them.
pub fn widest_line<'a>(lines: impl Iterator<Item = &'a str>, tab_size: usize) -> usize {
    let mut widest = 0;
    for line in lines {
        // A tab takes at most 16 columns, and most lines are too short to matter.
        if line.len().saturating_mul(16) > widest {
            let plain = line.len() <= MAX_SHOWN_CHARS && line.is_ascii() && !line.contains('\t');
            widest = widest.max(if plain { line.len() } else { expand_tabs(line, tab_size).chars().count() });
        }
    }
    widest
}

pub fn intraline_diff_ranges(old: &str, new: &str) -> (Option<Range<usize>>, Option<Range<usize>>) {
    if old == new || old.is_empty() || new.is_empty() {
        return (None, None);
    }
    let old_chars: Vec<(usize, char)> = old.char_indices().collect();
    let new_chars: Vec<(usize, char)> = new.char_indices().collect();
    let mut prefix = 0usize;
    while prefix < old_chars.len()
        && prefix < new_chars.len()
        && old_chars[prefix].1 == new_chars[prefix].1
    {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < (old_chars.len() - prefix)
        && suffix < (new_chars.len() - prefix)
        && old_chars[old_chars.len() - 1 - suffix].1 == new_chars[new_chars.len() - 1 - suffix].1
    {
        suffix += 1;
    }
    // Only highlight intra-line changes when the lines share some common context
    if prefix + suffix < 3 {
        return (None, None);
    }
    let old_start = if prefix < old_chars.len() {
        old_chars[prefix].0
    } else {
        old.len()
    };
    let old_end = if suffix == 0 {
        old.len()
    } else {
        old_chars[old_chars.len() - suffix].0
    };
    let new_start = if prefix < new_chars.len() {
        new_chars[prefix].0
    } else {
        new.len()
    };
    let new_end = if suffix == 0 {
        new.len()
    } else {
        new_chars[new_chars.len() - suffix].0
    };
    (
        (old_start < old_end).then_some(old_start..old_end),
        (new_start < new_end).then_some(new_start..new_end),
    )
}

pub fn styled_line_with_state(
    text: impl Into<SharedString>,
    path: &str,
    enabled: bool,
    state: &mut HighlightState,
) -> StyledText {
    styled_line_with_state_and_bg(text, path, enabled, state, None)
}

pub fn styled_line_with_state_and_bg(
    text: impl Into<SharedString>,
    path: &str,
    enabled: bool,
    state: &mut HighlightState,
    bg_highlight: Option<(Range<usize>, u32)>,
) -> StyledText {
    let text: SharedString = text.into();
    if text.is_empty() {
        return StyledText::new(text);
    }
    let spans = if enabled {
        highlight_line_with_state(text.as_ref(), path, state)
    } else {
        Vec::new()
    };
    let Some((bg_range, bg_color)) = bg_highlight.filter(|(r, _)| r.start < r.end && r.end <= text.len()) else {
        if spans.is_empty() {
            return StyledText::new(text);
        }
        return StyledText::new(text).with_highlights(spans.into_iter().map(|(range, color)| {
            (
                range,
                HighlightStyle {
                    color: Some(rgb(color).into()),
                    ..Default::default()
                },
            )
        }));
    };

    // Merge syntax foreground colors with the intra-line background highlight into sorted, non-overlapping spans.
    let mut points = Vec::with_capacity(spans.len() * 2 + 2);
    points.push(bg_range.start);
    points.push(bg_range.end);
    for (r, _) in &spans {
        points.push(r.start);
        points.push(r.end);
    }
    points.sort_unstable();
    points.dedup();

    let mut merged: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    // Both lists are in order, so each span is visited once.
    let mut next = 0;
    for win in points.windows(2) {
        let (a, b) = (win[0], win[1]);
        if a >= b {
            continue;
        }
        while spans.get(next).is_some_and(|(r, _)| r.end <= a) {
            next += 1;
        }
        let fg = spans
            .get(next)
            .filter(|(r, _)| r.start <= a && b <= r.end)
            .map(|(_, c)| rgb(*c).into());
        let bg = (bg_range.start <= a && b <= bg_range.end).then(|| rgb(bg_color).into());
        if fg.is_some() || bg.is_some() {
            merged.push((
                a..b,
                HighlightStyle {
                    color: fg,
                    background_color: bg,
                    ..Default::default()
                },
            ));
        }
    }
    if merged.is_empty() {
        StyledText::new(text)
    } else {
        StyledText::new(text).with_highlights(merged)
    }
}

pub fn highlight_line_with_state(
    line: &str,
    path: &str,
    state: &mut HighlightState,
) -> Vec<(Range<usize>, u32)> {
    let lang = detect_lang(path);
    match lang {
        Lang::Plain => Vec::new(),
        Lang::Markdown => highlight_markdown(line),
        Lang::Json => highlight_json(line),
        Lang::TomlYaml => highlight_toml_yaml(line),
        Lang::Markup => highlight_markup_with_state(line, state),
        _ => highlight_code_with_state(line, lang, state),
    }
}

#[cfg(test)]
pub fn highlight_line(line: &str, path: &str) -> Vec<(Range<usize>, u32)> {
    let mut state = HighlightState::Normal;
    highlight_line_with_state(line, path, &mut state)
}

fn highlight_markdown(line: &str) -> Vec<(Range<usize>, u32)> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        return vec![(0..line.len(), FUNCTION)];
    }
    if trimmed.starts_with("```") {
        return vec![(0..line.len(), COMMENT)];
    }
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != b'`' {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
            out.push((start..i, STRING));
        } else if line[i..].starts_with("http://") || line[i..].starts_with("https://") {
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b')' && bytes[i] != b']' {
                i += 1;
            }
            out.push((start..i, MACRO));
        } else if line[i..].starts_with("**") {
            let start = i;
            if let Some(end_rel) = line[i + 2..].find("**") {
                i = i + 2 + end_rel + 2;
                out.push((start..i, TYPE));
            } else {
                i += 2;
            }
        } else {
            i += line[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

fn highlight_json(line: &str) -> Vec<(Range<usize>, u32)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                out.push((i..bytes.len(), COMMENT));
                break;
            }
            b'"' => {
                let start = i;
                i = scan_string(bytes, i, b'"');
                let rest = line[i..].trim_start();
                let color = if rest.starts_with(':') { KEY } else { STRING };
                out.push((start..i, color));
            }
            b'0'..=b'9' | b'-' if bytes[i] != b'-' || bytes.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                let start = i;
                i += 1;
                while i < bytes.len()
                    && (bytes[i].is_ascii_digit() || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
                {
                    i += 1;
                }
                out.push((start..i, NUMBER));
            }
            b'a'..=b'z' => {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                if matches!(&line[start..i], "true" | "false" | "null") {
                    out.push((start..i, NUMBER));
                }
            }
            _ => i += line[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

fn highlight_toml_yaml(line: &str) -> Vec<(Range<usize>, u32)> {
    let trimmed = line.trim_start();
    let lead = line.len() - trimmed.len();
    if trimmed.starts_with('#') {
        return vec![(lead..line.len(), COMMENT)];
    }
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        return vec![(lead..line.len(), TYPE)];
    }
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = lead;
    // Highlight leading key before '=' or ':'
    let key_start = i;
    while i < bytes.len()
        && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-' | b'.'))
    {
        i += 1;
    }
    if i > key_start {
        let rest = line[i..].trim_start();
        if rest.starts_with('=') || rest.starts_with(':') {
            out.push((key_start..i, KEY));
        } else {
            i = key_start;
        }
    }
    while i < bytes.len() {
        match bytes[i] {
            b'#' => {
                out.push((i..bytes.len(), COMMENT));
                break;
            }
            b'"' | b'\'' => {
                let q = bytes[i];
                let start = i;
                i = scan_string(bytes, i, q);
                out.push((start..i, STRING));
            }
            b'0'..=b'9' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'_')) {
                    i += 1;
                }
                out.push((start..i, NUMBER));
            }
            b'a'..=b'z' | b'A'..=b'Z' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                if matches!(&line[start..i], "true" | "false" | "null" | "yes" | "no") {
                    out.push((start..i, NUMBER));
                }
            }
            _ => i += line[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

fn highlight_markup_with_state(line: &str, state: &mut HighlightState) -> Vec<(Range<usize>, u32)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    if *state == HighlightState::HtmlComment {
        if let Some(end_rel) = line.find("-->") {
            let end = end_rel + 3;
            out.push((0..end, COMMENT));
            *state = HighlightState::Normal;
            i = end;
        } else {
            return vec![(0..bytes.len(), COMMENT)];
        }
    } else if *state == HighlightState::BlockComment {
        if let Some(end_rel) = line.find("*/") {
            let end = end_rel + 2;
            out.push((0..end, COMMENT));
            *state = HighlightState::Normal;
            i = end;
        } else {
            return vec![(0..bytes.len(), COMMENT)];
        }
    }
    while i < bytes.len() {
        if line[i..].starts_with("<!--") {
            if let Some(end_rel) = line[i + 4..].find("-->") {
                let end = i + 4 + end_rel + 3;
                out.push((i..end, COMMENT));
                i = end;
                continue;
            } else {
                out.push((i..bytes.len(), COMMENT));
                *state = HighlightState::HtmlComment;
                break;
            }
        }
        if line[i..].starts_with("/*") {
            if let Some(end_rel) = line[i + 2..].find("*/") {
                let end = i + 2 + end_rel + 2;
                out.push((i..end, COMMENT));
                i = end;
                continue;
            } else {
                out.push((i..bytes.len(), COMMENT));
                *state = HighlightState::BlockComment;
                break;
            }
        }
        match bytes[i] {
            b'"' | b'\'' => {
                let q = bytes[i];
                let start = i;
                i = scan_string(bytes, i, q);
                out.push((start..i, STRING));
            }
            b'<' => {
                let start = i;
                i += 1;
                if i < bytes.len() && bytes[i] == b'/' {
                    i += 1;
                }
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                    i += 1;
                }
                out.push((start..i, KEY));
            }
            b'>' => {
                out.push((i..i + 1, KEY));
                i += 1;
            }
            b'a'..=b'z' | b'A'..=b'Z' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_')) {
                    i += 1;
                }
                if bytes.get(i) == Some(&b'=') || bytes.get(i) == Some(&b':') {
                    out.push((start..i, NUMBER));
                }
            }
            _ => i += line[i..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

fn python_string_prefix_len(bytes: &[u8], i: usize) -> Option<usize> {
    let is_prefix = |b: u8| matches!(b, b'r' | b'R' | b'u' | b'U' | b'b' | b'B' | b'f' | b'F');
    if i + 1 < bytes.len() && is_prefix(bytes[i]) {
        if matches!(bytes[i + 1], b'\'' | b'"') {
            return Some(1);
        }
        if i + 2 < bytes.len() && is_prefix(bytes[i + 1]) && matches!(bytes[i + 2], b'\'' | b'"') {
            return Some(2);
        }
    }
    None
}

fn advance_utf8_char(bytes: &[u8], idx: usize) -> usize {
    if idx >= bytes.len() {
        return bytes.len();
    }
    let mut next = idx + 1;
    while next < bytes.len() && (bytes[next] & 0xC0) == 0x80 {
        next += 1;
    }
    next
}

fn find_triple_quote(bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
    let mut i = start;
    while i + 2 < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i = advance_utf8_char(bytes, i + 1);
            continue;
        }
        if bytes[i] == quote && bytes[i + 1] == quote && bytes[i + 2] == quote {
            return Some(i + 3);
        }
        i = advance_utf8_char(bytes, i);
    }
    None
}

fn highlight_code_with_state(
    line: &str,
    lang: Lang,
    state: &mut HighlightState,
) -> Vec<(Range<usize>, u32)> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    let hash_comments = matches!(lang, Lang::Python | Lang::Shell);
    let slash_comments = matches!(lang, Lang::Rust | Lang::JsTs | Lang::CLike);
    let dash_comments = lang == Lang::Sql;

    match *state {
        HighlightState::TripleSingle | HighlightState::TripleDouble => {
            let q = if *state == HighlightState::TripleSingle {
                b'\''
            } else {
                b'"'
            };
            if let Some(end) = find_triple_quote(bytes, 0, q) {
                out.push((0..end, STRING));
                *state = HighlightState::Normal;
                i = end;
            } else {
                if !bytes.is_empty() {
                    out.push((0..bytes.len(), STRING));
                }
                return out;
            }
        }
        HighlightState::BlockComment => {
            if let Some(end_rel) = line.find("*/") {
                let end = end_rel + 2;
                out.push((0..end, COMMENT));
                *state = HighlightState::Normal;
                i = end;
            } else {
                if !bytes.is_empty() {
                    out.push((0..bytes.len(), COMMENT));
                }
                return out;
            }
        }
        HighlightState::Normal | HighlightState::HtmlComment => {}
    }

    while i < bytes.len() {
        let b = bytes[i];
        // Line comments
        if slash_comments && b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            out.push((i..bytes.len(), COMMENT));
            break;
        }
        if slash_comments && b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let start = i;
            if let Some(end_rel) = line[i + 2..].find("*/") {
                i = i + 2 + end_rel + 2;
                out.push((start..i, COMMENT));
            } else {
                out.push((start..bytes.len(), COMMENT));
                *state = HighlightState::BlockComment;
                break;
            }
            continue;
        }
        if hash_comments && b == b'#' {
            out.push((i..bytes.len(), COMMENT));
            break;
        }
        if dash_comments && b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            out.push((i..bytes.len(), COMMENT));
            break;
        }
        // Rust attributes / Python decorators / C preprocessor
        if (lang == Lang::Rust && b == b'#' && bytes.get(i + 1) == Some(&b'['))
            || (lang == Lang::CLike && b == b'#' && line[..i].trim().is_empty())
        {
            out.push((i..bytes.len(), MACRO));
            break;
        }
        if matches!(lang, Lang::Python | Lang::JsTs | Lang::CLike) && b == b'@' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'.')) {
                i += 1;
            }
            out.push((start..i, MACRO));
            continue;
        }
        // Python prefixed strings and triple-quoted docstrings (''' / """)
        if lang == Lang::Python {
            let prefix_len = python_string_prefix_len(bytes, i).unwrap_or(0);
            let q_pos = i + prefix_len;
            if q_pos < bytes.len() && matches!(bytes[q_pos], b'\'' | b'"') {
                let q = bytes[q_pos];
                let start = i;
                if bytes.get(q_pos..q_pos + 3) == Some(&[q, q, q]) {
                    if let Some(end) = find_triple_quote(bytes, q_pos + 3, q) {
                        out.push((start..end, STRING));
                        i = end;
                    } else {
                        out.push((start..bytes.len(), STRING));
                        *state = if q == b'\'' {
                            HighlightState::TripleSingle
                        } else {
                            HighlightState::TripleDouble
                        };
                        break;
                    }
                } else {
                    i = scan_string(bytes, q_pos, q);
                    out.push((start..i, STRING));
                }
                continue;
            }
        }
        // Strings & char literals
        if b == b'"' || (b == b'`' && lang == Lang::JsTs) || (b == b'\'' && lang != Lang::Rust) {
            let start = i;
            i = scan_string(bytes, i, b);
            out.push((start..i, STRING));
            continue;
        }
        if b == b'\'' && lang == Lang::Rust {
            // Distinguish char literal 'a' / '\n' from lifetime 'a
            let start = i;
            if bytes.get(i + 1) == Some(&b'\\') {
                i = scan_string(bytes, i, b'\'');
                out.push((start..i, STRING));
                continue;
            } else if bytes.get(i + 2) == Some(&b'\'') {
                i += 3;
                out.push((start..i, STRING));
                continue;
            } else {
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                out.push((start..i, MACRO));
                continue;
            }
        }
        // Numbers
        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'.'))
            {
                i += 1;
            }
            out.push((start..i, NUMBER));
            continue;
        }
        // Identifiers, keywords, types, functions, macros
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &line[start..i];
            if lang == Lang::Rust && bytes.get(i) == Some(&b'!') {
                i += 1;
                out.push((start..i, MACRO));
            } else if is_literal_constant(word) {
                out.push((start..i, NUMBER));
            } else if is_keyword(word, lang) {
                out.push((start..i, KEYWORD));
            } else if is_builtin_type(word, lang)
                || word.chars().next().is_some_and(char::is_uppercase)
            {
                out.push((start..i, TYPE));
            } else if bytes.get(i) == Some(&b'(') {
                out.push((start..i, FUNCTION));
            }
            continue;
        }
        // Multi-char operators
        if matches!(b, b'-' | b'=' | b':' | b'!' | b'<' | b'>')
            && bytes
                .get(i + 1)
                .is_some_and(|&n| matches!(n, b'>' | b'=' | b':'))
        {
            out.push((i..i + 2, OPERATOR));
            i += 2;
            continue;
        }
        i += line[i..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

fn scan_string(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i = advance_utf8_char(bytes, i + 1);
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i = advance_utf8_char(bytes, i);
    }
    bytes.len()
}

fn is_literal_constant(word: &str) -> bool {
    matches!(
        word,
        "true" | "false" | "True" | "False" | "None" | "null" | "nil" | "undefined" | "NULL"
    )
}

fn is_keyword(word: &str, lang: Lang) -> bool {
    match lang {
        Lang::Rust => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "const"
                | "continue"
                | "crate"
                | "dyn"
                | "else"
                | "enum"
                | "extern"
                | "fn"
                | "for"
                | "if"
                | "impl"
                | "in"
                | "let"
                | "loop"
                | "match"
                | "mod"
                | "move"
                | "mut"
                | "pub"
                | "ref"
                | "return"
                | "self"
                | "static"
                | "struct"
                | "super"
                | "trait"
                | "type"
                | "unsafe"
                | "use"
                | "where"
                | "while"
        ),
        Lang::Python => matches!(
            word,
            "and" | "as"
                | "assert"
                | "async"
                | "await"
                | "break"
                | "class"
                | "continue"
                | "def"
                | "del"
                | "elif"
                | "else"
                | "except"
                | "finally"
                | "for"
                | "from"
                | "global"
                | "if"
                | "import"
                | "in"
                | "is"
                | "lambda"
                | "nonlocal"
                | "not"
                | "or"
                | "pass"
                | "raise"
                | "return"
                | "try"
                | "while"
                | "with"
                | "yield"
        ),
        Lang::JsTs => matches!(
            word,
            "async" | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "export"
                | "extends"
                | "finally"
                | "for"
                | "from"
                | "function"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "instanceof"
                | "interface"
                | "let"
                | "new"
                | "of"
                | "private"
                | "protected"
                | "public"
                | "readonly"
                | "return"
                | "static"
                | "switch"
                | "this"
                | "throw"
                | "try"
                | "type"
                | "typeof"
                | "var"
                | "void"
                | "while"
                | "yield"
        ),
        Lang::Sql => matches!(
            word.to_ascii_uppercase().as_str(),
            "SELECT" | "FROM" | "WHERE" | "JOIN" | "LEFT" | "RIGHT" | "INNER" | "ON" | "AS"
                | "AND" | "OR" | "NOT" | "IN" | "INSERT" | "INTO" | "VALUES" | "UPDATE" | "SET"
                | "DELETE" | "CREATE" | "TABLE" | "DROP" | "ORDER" | "BY" | "GROUP" | "LIMIT"
        ),
        Lang::Shell => matches!(
            word,
            "if" | "then" | "else" | "elif" | "fi" | "for" | "while" | "do" | "done" | "case"
                | "esac" | "in" | "function" | "local" | "export" | "return" | "exit"
        ),
        _ => matches!(
            word,
            "if" | "else"
                | "for"
                | "while"
                | "return"
                | "break"
                | "continue"
                | "switch"
                | "case"
                | "default"
                | "struct"
                | "enum"
                | "class"
                | "interface"
                | "func"
                | "fn"
                | "def"
                | "let"
                | "var"
                | "const"
                | "static"
                | "public"
                | "private"
                | "protected"
                | "package"
                | "import"
                | "try"
                | "catch"
                | "throw"
                | "new"
                | "void"
                | "auto"
                | "type"
                | "defer"
                | "go"
        ),
    }
}

fn is_builtin_type(word: &str, lang: Lang) -> bool {
    match lang {
        Lang::Rust => matches!(
            word,
            "bool" | "char" | "str" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8"
                | "i16" | "i32" | "i64" | "i128" | "isize" | "f32" | "f64" | "Self"
        ),
        Lang::Python => matches!(
            word,
            "int" | "float" | "str" | "bool" | "list" | "dict" | "set" | "tuple" | "bytes"
                | "self"
        ),
        Lang::JsTs => matches!(word, "string" | "number" | "boolean" | "any" | "unknown" | "never"),
        _ => matches!(word, "int" | "long" | "float" | "double" | "char" | "bool" | "string" | "size_t"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_rust_tokens_individually() {
        let line = r#"pub fn greet(name: &str) -> usize { println!("hi"); 42 } // ok"#;
        let spans = highlight_line(line, "src/main.rs");
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "pub" && *c == KEYWORD));
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "fn" && *c == KEYWORD));
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "greet" && *c == FUNCTION));
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "str" && *c == TYPE));
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "println!" && *c == MACRO));
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "\"hi\"" && *c == STRING));
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "42" && *c == NUMBER));
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "// ok" && *c == COMMENT));
    }

    #[test]
    fn highlights_json_keys_and_values() {
        let line = r#"  "version": 1, "active": true, "name": "GitScylla""#;
        let spans = highlight_line(line, "package.json");
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "\"version\"" && *c == KEY));
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "1" && *c == NUMBER));
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "true" && *c == NUMBER));
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "\"GitScylla\"" && *c == STRING));
    }

    #[test]
    fn highlights_python_multiline_triple_quote_docstrings() {
        let lines = [
            "def solve(x):",
            "    '''First line with for and class keywords",
            "    second line with None and 123",
            "    closing line'''",
            "    return x + 1",
        ];
        let mut state = HighlightState::Normal;
        let s0 = highlight_line_with_state(lines[0], "day1.py", &mut state);
        assert_eq!(state, HighlightState::Normal);
        assert!(s0.iter().any(|(r, c)| &lines[0][r.clone()] == "def" && *c == KEYWORD));

        let s1 = highlight_line_with_state(lines[1], "day1.py", &mut state);
        assert_eq!(state, HighlightState::TripleSingle);
        assert_eq!(s1, vec![(4..lines[1].len(), STRING)]);

        let s2 = highlight_line_with_state(lines[2], "day1.py", &mut state);
        assert_eq!(state, HighlightState::TripleSingle);
        assert_eq!(s2, vec![(0..lines[2].len(), STRING)]);

        let s3 = highlight_line_with_state(lines[3], "day1.py", &mut state);
        assert_eq!(state, HighlightState::Normal);
        assert_eq!(s3, vec![(0..lines[3].len(), STRING)]);

        let s4 = highlight_line_with_state(lines[4], "day1.py", &mut state);
        assert_eq!(state, HighlightState::Normal);
        assert!(s4.iter().any(|(r, c)| &lines[4][r.clone()] == "return" && *c == KEYWORD));
        assert!(s4.iter().any(|(r, c)| &lines[4][r.clone()] == "1" && *c == NUMBER));
    }

    #[test]
    fn expands_tabs_to_configured_tab_stops() {
        assert_eq!(expand_tabs("\thello", 2), "  hello");
        assert_eq!(expand_tabs("\thello", 4), "    hello");
        assert_eq!(expand_tabs("ab\tc", 4), "ab  c");
        assert_eq!(expand_tabs("no tabs", 8), "no tabs");
    }

    #[test]
    fn computes_intraline_diff_ranges_on_modified_lines() {
        let old = r#"fn try_main(args: clap::ArgMatches<'_>) -> Result<()> {"#;
        let new = r#"fn try_main(args: clap::ArgMatches) -> Result<()> {"#;
        let (old_r, new_r) = intraline_diff_ranges(old, new);
        assert_eq!(old_r.as_ref().map(|r| &old[r.clone()]), Some("<'_>"));
        assert_eq!(new_r, None);
    }

    #[test]
    fn highlights_multiline_document_and_merges_selection_without_overlap() {
        let doc = "/* start\nend */\nfn main() -> usize { 42 }\n";
        let spans = highlight_document(doc, "main.rs");
        assert!(spans.iter().any(|(r, c)| &doc[r.clone()] == "/* start" && *c == COMMENT));
        assert!(spans.iter().any(|(r, c)| &doc[r.clone()] == "end */" && *c == COMMENT));
        assert!(spans.iter().any(|(r, c)| &doc[r.clone()] == "fn" && *c == KEYWORD));
        assert!(spans.iter().any(|(r, c)| &doc[r.clone()] == "42" && *c == NUMBER));

        let merged = merge_syntax_and_selection(&spans, Some(5..20));
        for pair in merged.windows(2) {
            assert!(pair[0].0.end <= pair[1].0.start, "ranges must stay sorted and non-overlapping");
        }
        assert!(merged.iter().any(|(r, s)| *r == (5..20) && s.background_color.is_some()));

        let with_matches = merge_editor_highlights(&spans, &[16..18, 19..23], Some(19..23), None);
        for pair in with_matches.windows(2) {
            assert!(pair[0].0.end <= pair[1].0.start);
        }
        assert!(with_matches.iter().any(|(r, s)| *r == (19..23) && s.background_color.is_some()));
    }

    #[test]
    fn highlights_additional_languages_and_reports_language_labels() {
        assert_eq!(language_label("app.rs"), "Rust");
        assert_eq!(language_label("script.py"), "Python");
        assert_eq!(language_label("index.tsx"), "JS / TS");
        assert_eq!(language_label("main.go"), "C / C++ / Java / Go");
        assert_eq!(language_label("config.toml"), "TOML / YAML");
        assert_eq!(language_label("deploy.sh"), "Shell");
        assert_eq!(language_label("page.html"), "HTML / CSS / XML");
        assert_eq!(language_label("README.md"), "Markdown");
        assert_eq!(language_label("query.sql"), "SQL");
        assert_eq!(language_label("notes.txt"), "Plain Text");

        let js = highlight_line("export const total = 42; // sum", "app.ts");
        assert!(js.iter().any(|(r, c)| &"export const total = 42; // sum"[r.clone()] == "const" && *c == KEYWORD));
        assert!(js.iter().any(|(r, c)| &"export const total = 42; // sum"[r.clone()] == "42" && *c == NUMBER));

        let sh = highlight_line("if [ -f foo ]; then echo \"ok\"; fi # done", "run.sh");
        assert!(sh.iter().any(|(_, c)| *c == KEYWORD));
        assert!(sh.iter().any(|(_, c)| *c == STRING));
        assert!(sh.iter().any(|(_, c)| *c == COMMENT));

        let sql = highlight_line("SELECT id FROM users WHERE active = 1 -- filter", "q.sql");
        assert!(sql.iter().any(|(_, c)| *c == KEYWORD));
        assert!(sql.iter().any(|(_, c)| *c == COMMENT));

        let toml = highlight_line("timeout = 60 # seconds", "Cargo.toml");
        assert!(toml.iter().any(|(_, c)| *c == KEY));
        assert!(toml.iter().any(|(_, c)| *c == NUMBER));
        assert!(toml.iter().any(|(_, c)| *c == COMMENT));
    }

    #[test]
    fn highlights_go_html_css_markdown_and_escaped_strings() {
        let go_line = r#"package main // entry "escaped \"quote\"""#;
        let go = highlight_line(go_line, "main.go");
        assert!(go.iter().any(|(r, c)| &go_line[r.clone()] == "package" && *c == KEYWORD));
        assert!(go.iter().any(|(_, c)| *c == COMMENT));

        let html_line = r#"<div class="box">hi</div>"#;
        let html = highlight_line(html_line, "index.html");
        assert!(!html.is_empty());

        let md_line = "## Heading with `code`";
        let md = highlight_line(md_line, "README.md");
        assert!(!md.is_empty());

        assert!(highlight_line("", "main.rs").is_empty());
        assert!(highlight_line("   \t  ", "main.rs").is_empty());
    }

    #[test]
    fn intraline_diff_handles_identical_different_and_unicode_lines() {
        assert_eq!(intraline_diff_ranges("same line", "same line"), (None, None));

        // Wholly dissimilar lines suppress noisy full-line intraline highlight
        assert_eq!(intraline_diff_ranges("alpha", "omega"), (None, None));

        // Partial modification highlights only the differing middle span
        let (o, n) = intraline_diff_ranges("fn alpha_value()", "fn omega_value()");
        assert_eq!(o.as_ref().map(|r| &"fn alpha_value()"[r.clone()]), Some("alph"));
        assert_eq!(n.as_ref().map(|r| &"fn omega_value()"[r.clone()]), Some("omeg"));

        // Pure insertion
        let (o, n) = intraline_diff_ranges("hello world", "hello brave world");
        assert_eq!(o, None);
        assert_eq!(n.as_ref().map(|r| &"hello brave world"[r.clone()]), Some("brave "));

        // Multi-byte UTF-8 boundary safe
        let old = "café naïve";
        let new = "café résumé";
        let (o, n) = intraline_diff_ranges(old, new);
        assert!(o.is_some() && n.is_some());
        let _ = &old[o.unwrap()];
        let _ = &new[n.unwrap()];
    }

    #[test]
    fn styled_line_with_state_and_bg_handles_inline_highlight_and_tabs() {
        let mut state = HighlightState::default();
        let expanded = expand_tabs("\tlet x = 42; // val", 4);
        assert!(expanded.starts_with("    let x = 42;"));
        let spans = highlight_line_with_state(&expanded, "main.rs", &mut state);
        assert!(spans.iter().any(|(r, c)| &expanded[r.clone()] == "let" && *c == KEYWORD));
        assert!(spans.iter().any(|(r, c)| &expanded[r.clone()] == "42" && *c == NUMBER));

        let mut state2 = HighlightState::default();
        let _styled = styled_line_with_state_and_bg(
            expanded.clone(),
            "main.rs",
            true,
            &mut state2,
            Some((8..12, 0x334455)),
        );
        let _plain = styled_line_with_state_and_bg("", "main.rs", true, &mut state2, None);
    }

    #[test]
    fn highlights_escaped_multibyte_utf8_in_strings_and_triple_quotes() {
        let line = "let s = \"café \\é 🚀\"; let n = 42;";
        let spans = highlight_line(line, "a.rs");
        for (r, _) in &spans {
            assert!(line.is_char_boundary(r.start) && line.is_char_boundary(r.end));
        }
        assert!(spans.iter().any(|(r, c)| &line[r.clone()] == "42" && *c == NUMBER));

        let py = "x = \"\"\"hello \\é world\"\"\" + 7";
        let py_spans = highlight_line(py, "a.py");
        for (r, _) in &py_spans {
            assert!(py.is_char_boundary(r.start) && py.is_char_boundary(r.end));
        }
        assert!(py_spans.iter().any(|(r, c)| &py[r.clone()] == "7" && *c == NUMBER));
    }

    #[test]
    fn random_text_is_always_highlighted_in_order_and_on_character_boundaries() {
        use crate::git::patch_tests::Random;
        const PIECES: [&str; 34] = [
            "\"", "'", "`", "\\", "/*", "*/", "//", "#", "--", "<!--", "-->", "<", "</", ">", "\"\"\"", "'''", "é", "🎉",
            " ", "\t", "\n", "\r\n", "a", "fn", "r\"", "Type(", "1.5e-", "@x.", "**", "https://é", "- [", "]", "key: ", "日本",
        ];
        let mut random = Random(11);
        for file in ["a.rs", "a.py", "a.ts", "a.c", "a.json", "a.yaml", "a.sh", "a.html", "a.md", "a.sql", "a.txt"] {
            for _ in 0..400 {
                let text: String = (0..random.below(24)).map(|_| PIECES[random.below(PIECES.len())]).collect();
                let check = |ranges: Vec<Range<usize>>, what: &str| {
                    let mut end = 0;
                    for range in ranges {
                        assert!(range.start >= end && range.end > range.start, "{what} {file} {text:?} {range:?}");
                        assert!(text.get(range.clone()).is_some(), "{what} {file} {text:?} {range:?}");
                        end = range.end;
                    }
                };
                let spans = highlight_document(&text, file);
                check(spans.iter().map(|(range, _)| range.clone()).collect(), "document");
                let mut pick = || {
                    let (a, b) = (random.below(text.len() + 1), random.below(text.len() + 1));
                    text.floor_char_boundary(a.min(b))..text.floor_char_boundary(a.max(b))
                };
                let (first, second, selection) = (pick(), pick(), pick());
                let selected = |merged: &[(Range<usize>, HighlightStyle)]| -> usize {
                    let color = Some(rgb(0x3b6396).into());
                    merged.iter().filter(|(_, style)| style.background_color == color).map(|(range, _)| range.len()).sum()
                };
                let merged = merge_syntax_and_selection(&spans, Some(selection.clone()));
                assert_eq!(selected(&merged), selection.len(), "{file} {text:?}");
                check(merged.into_iter().map(|(range, _)| range).collect(), "selection");
                let mut matches = vec![first.clone()];
                if second.start >= first.end {
                    matches.push(second);
                }
                let merged = merge_editor_highlights(&spans, &matches, Some(first), Some(selection.clone()));
                assert_eq!(selected(&merged), selection.len(), "{file} {text:?}");
                check(merged.into_iter().map(|(range, _)| range).collect(), "editor");
            }
        }
    }

    #[test]
    fn random_line_changes_mark_exactly_the_differing_middle() {
        use crate::git::patch_tests::Random;
        let mut random = Random(5);
        let mut word = |max: usize| -> String { (0..random.below(max)).map(|_| ['a', 'b', 'é', '🎉'][random.below(4)]).collect() };
        for _ in 0..2000 {
            let (start, end) = (word(5), word(5));
            let (old, new) = (format!("{start}{}{end}", word(4)), format!("{start}{}{end}", word(4)));
            let (was, now) = intraline_diff_ranges(&old, &new);
            let cut = |text: &str, range: &Option<Range<usize>>| {
                range.clone().map_or_else(|| text.to_string(), |range| format!("{}{}", &text[..range.start], &text[range.end..]))
            };
            if was.is_some() || now.is_some() {
                assert_eq!(cut(&old, &was), cut(&new, &now), "{old} {new}");
            }
        }
    }

    #[test]
    fn the_end_of_a_very_long_line_is_only_counted() {
        let text = "é=1;".repeat(400_000);
        let shown = expand_tabs(&text, 4);
        assert!(shown.starts_with("é=1;é") && shown.ends_with(" … 1590000 more characters"), "{}", shown.len());
        assert_eq!(expand_tabs(&"a".repeat(MAX_SHOWN_CHARS), 4).len(), MAX_SHOWN_CHARS);
        assert_eq!(widest_line(["a\tb", "long line", &text].into_iter(), 4), shown.chars().count());
        assert_eq!(widest_line(["a\t\tb", "seven c"].into_iter(), 4), 9);
        // Marking the changed part takes one pass over the colors.
        let started = std::time::Instant::now();
        styled_line_with_state_and_bg("var a=1;".repeat(50_000), "a.js", true, &mut HighlightState::Normal, Some((8..80_000, 0xff)));
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }
}
