//! Connects the text fields and the terminal to the system's text input: the emoji picker, dictation,
//! accents, text expanders, and languages whose characters are composed from several keys.
//! The system counts text in UTF-16 units, while the fields use byte offsets.

use super::*;
use gpui::{Bounds, EntityInputHandler, Point, UTF16Selection};
use std::ops::Range;

/// Text still being composed. It is already in its field, but the next input replaces it.
/// The terminal's text is only shown, because the shell must not see it before it is final.
pub(crate) struct Composition {
    field: Field,
    range: Range<usize>,
    text: String,
}

/// Where the active field was last painted, so the system can place its pop-ups.
pub(crate) struct InputSpot {
    pub(super) field: Field,
    /// Missing for hidden and empty text.
    pub(super) layout: Option<code_text::FieldLayout>,
    pub(super) caret: Bounds<Pixels>,
}

pub(super) fn composing_style() -> gpui::HighlightStyle {
    gpui::HighlightStyle {
        underline: Some(gpui::UnderlineStyle { thickness: px(1.), ..Default::default() }),
        ..Default::default()
    }
}

/// Remembers where the terminal's cursor is painted.
pub(crate) fn mark_terminal_cursor(spot: std::rc::Rc<std::cell::RefCell<Option<InputSpot>>>) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |caret, _, _, _| {
            spot.replace(Some(InputSpot { field: Field::Terminal, layout: None, caret }));
        },
    )
    .absolute()
    .inset_0()
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The byte offset of a UTF-16 offset, rounded up to a whole character and limited to the text.
fn byte_offset(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (offset, ch) in text.char_indices() {
        if units >= utf16 {
            return offset;
        }
        units += ch.len_utf16();
    }
    text.len()
}

fn byte_range(text: &str, utf16: &Range<usize>) -> Range<usize> {
    let start = byte_offset(text, utf16.start);
    start..byte_offset(text, utf16.end).max(start)
}

fn utf16_range(text: &str, bytes: &Range<usize>) -> Range<usize> {
    let start = utf16_len(&text[..bytes.start]);
    start..start + utf16_len(&text[bytes.clone()])
}

impl App {
    /// Installs the handler for both places that can have the keyboard focus. It stays installed
    /// while no field is active, so nothing typed right after opening a field is lost.
    pub(super) fn text_input_target(&self, cx: &Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let handles = [self.focus.clone(), self.modal_focus.clone()];
        gpui::canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                for handle in &handles {
                    window.handle_input(handle, gpui::ElementInputHandler::new(bounds, view.clone()), cx);
                }
            },
        )
        .absolute()
        .size_0()
    }

    /// The field that receives typed text. A field behind a dialog or menu does not.
    fn input_field_target(&self, window: &Window) -> Option<Field> {
        let field = self.editing?;
        if (self.modal_focus.is_focused(window) || self.has_focused_popup()) && !self.is_editing_active_popup() {
            return None;
        }
        let exists = match field {
            Field::Terminal => self.terminal_open && self.terminals.get(self.active_terminal).is_some(),
            _ => self.field_text(field).is_some(),
        };
        exists.then_some(field)
    }

    /// Hidden passwords and tokens are never handed to the system.
    pub(super) fn is_hidden_text(&self, field: Field) -> bool {
        match field {
            Field::AiApiKey => !self.ai_show_key,
            Field::GitLabToken | Field::GitHubToken => true,
            Field::Extra => self.dialog.as_ref().is_some_and(|d| d.kind == "Git Credentials" && !d.show_password),
            _ => false,
        }
    }

    /// The text being composed in this field, unless the field has changed since.
    fn composition_in(&self, field: Field) -> Option<&Composition> {
        self.composition.as_ref().filter(|c| {
            c.field == field
                && self.editing == Some(field)
                && (field == Field::Terminal
                    || self.field_text(field).and_then(|text| text.get(c.range.clone())) == Some(c.text.as_str()))
        })
    }

    pub(super) fn composed_range(&self, field: Field) -> Option<Range<usize>> {
        self.composition_in(field).map(|c| c.range.clone())
    }

    pub(crate) fn terminal_composition(&self) -> Option<String> {
        self.composition_in(Field::Terminal).map(|c| c.text.clone())
    }

    pub(super) fn drop_stale_composition(&mut self) {
        if self.editing.is_none_or(|field| self.composition_in(field).is_none()) {
            self.composition = None;
        }
    }

    fn selected_bytes(&self, text: &str) -> Range<usize> {
        let cursor = text.floor_char_boundary(self.cursor.min(text.len()));
        let anchor = text.floor_char_boundary(self.selection_anchor.min(text.len()));
        cursor.min(anchor)..cursor.max(anchor)
    }

    /// Replaces what the system names, else the text being composed, else the selection.
    /// Returns the replaced bytes, or nothing when there is nothing to do.
    fn system_edit(&mut self, field: Field, range: Option<Range<usize>>, text: &str) -> Option<Range<usize>> {
        let value = self.field_text(field)?;
        let composed = self.composed_range(field);
        let target = match (&range, &composed) {
            (Some(range), _) => byte_range(value, range),
            (None, Some(composed)) => composed.clone(),
            // Ending a composition that never started must not delete the selection.
            (None, None) if text.is_empty() => return None,
            (None, None) => self.selected_bytes(value),
        };
        // Composing is a single step for undo, whichever keys it took.
        self.replace_text(field, target.clone(), text, composed.is_none());
        self.reveal_cursor.set(true);
        Some(target)
    }

    fn send_to_terminal(&mut self, text: &str) {
        if let Some(pty) = self.terminals.get(self.active_terminal) {
            pty.write_bytes(text.replace("\r\n", "\r").replace('\n', "\r").as_bytes());
        }
    }
}

/// Text from the system without control characters, on one line where the field has only one.
fn clean(field: Field, text: &str) -> String {
    let lines = matches!(field, Field::Description | Field::Merge | Field::FileEditor | Field::Terminal);
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter_map(|ch| match ch {
            '\n' if !lines => Some(' '),
            '\n' | '\t' => Some(ch),
            _ if ch.is_control() => None,
            _ => Some(ch),
        })
        .collect()
}

impl EntityInputHandler for App {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let field = self.input_field_target(window).filter(|&field| !self.is_hidden_text(field))?;
        let text = self.field_text(field)?;
        let bytes = byte_range(text, &range);
        *adjusted = Some(utf16_range(text, &bytes));
        Some(text[bytes].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let field = self.input_field_target(window)?;
        let Some(text) = self.field_text(field) else {
            let end = self.composition_in(field).map_or(0, |c| utf16_len(&c.text));
            return Some(UTF16Selection { range: end..end, reversed: false });
        };
        Some(UTF16Selection {
            range: utf16_range(text, &self.selected_bytes(text)),
            reversed: self.cursor < self.selection_anchor,
        })
    }

    fn marked_text_range(&self, window: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let field = self.input_field_target(window)?;
        let composition = self.composition_in(field)?;
        Some(match self.field_text(field) {
            Some(text) => utf16_range(text, &composition.range),
            None => 0..utf16_len(&composition.text),
        })
    }

    /// Keeps what was composed so far.
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input_field_target(window) == Some(Field::Terminal) {
            if let Some(text) = self.terminal_composition() {
                self.send_to_terminal(&text);
            }
        }
        self.composition = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(field) = self.input_field_target(window) {
            let cleaned = clean(field, text);
            // A lone control character is a key, not text.
            if cleaned.is_empty() && !text.is_empty() {
                return;
            }
            if field == Field::Terminal {
                self.send_to_terminal(&cleaned);
            } else {
                self.system_edit(field, range, &cleaned);
            }
        }
        self.composition = None;
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.input_field_target(window) else {
            self.composition = None;
            return;
        };
        let text = clean(field, new_text);
        let start = if field == Field::Terminal {
            0
        } else {
            let Some(replaced) = self.system_edit(field, range, &text) else {
                return;
            };
            if let Some(selection) = new_selection {
                let selection = byte_range(&text, &selection);
                self.selection_anchor = replaced.start + selection.start;
                self.cursor = replaced.start + selection.end;
            }
            replaced.start
        };
        self.composition =
            (!text.is_empty()).then(|| Composition { field, range: start..start + text.len(), text });
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let field = self.input_field_target(window)?;
        let spot = self.input_spot.borrow();
        let spot = spot.as_ref().filter(|spot| spot.field == field)?;
        let start = spot.layout.as_ref().zip(self.field_text(field)).and_then(|(layout, text)| {
            let origin = layout.position_for_index(byte_offset(text, range.start))?;
            Some(Bounds::new(origin, gpui::size(spot.caret.size.width, layout.line_height())))
        });
        Some(start.unwrap_or(spot.caret))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let field = self.input_field_target(window)?;
        let spot = self.input_spot.borrow();
        let layout = spot.as_ref().filter(|spot| spot.field == field)?.layout.as_ref()?;
        let text = self.field_text(field)?;
        Some(utf16_len(&text[..Self::text_index_from_position(layout, text, false, point)]))
    }
}
