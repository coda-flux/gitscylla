//! Configurable UI font roles, live render-pass font state, and system font discovery.

use crate::UiMetrics;
use std::cell::RefCell;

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

thread_local! {
    static RENDER_UI_FONT: RefCell<String> = const { RefCell::new(String::new()) };
    static RENDER_GRAPH_FONT: RefCell<String> = const { RefCell::new(String::new()) };
    static RENDER_CODE_FONT: RefCell<String> = const { RefCell::new(String::new()) };
    static RENDER_TERMINAL_FONT: RefCell<String> = const { RefCell::new(String::new()) };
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

#[cfg(test)]
mod tests {
    use super::*;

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
