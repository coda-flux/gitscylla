//! The AI Log tab of the bottom panel: every AI request with its prompt, thinking and reply.

use super::*;
use crate::ai_log::{Entry, Part, State};
use gpui::div;

impl App {
    pub(super) fn ai_log_screen(&self, entries: Vec<Entry>, recorded: usize, cx: &Context<Self>) -> Stateful<Div> {
        let z = self.zoom_scale();
        column()
            .id("ai-log-screen")
            .track_scroll(&self.ai_log_scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_3()
            .py_2()
            .gap_3()
            .text_size(px(12. * z))
            .when(entries.is_empty(), |list| {
                list.child(label(
                    if recorded > 0 {
                        "No AI requests match this search."
                    } else {
                        "Nothing yet. When you use an AI action, its prompt, thinking and reply appear here as they arrive."
                    },
                    MUTED,
                ))
            })
            // Oldest at the top, newest at the bottom, like the Git Console.
            .children(entries.into_iter().map(|entry| self.ai_log_entry(entry, cx)))
    }

    fn ai_log_entry(&self, entry: Entry, cx: &Context<Self>) -> Div {
        let secs = entry.elapsed().as_secs_f32();
        let (state, color) = match entry.state {
            State::Running => (format!("Running · {}s", secs as u32), AI),
            State::Done => (format!("✓ Done · {secs:.1}s"), GREEN),
            State::Failed => (format!("✗ Failed · {secs:.1}s"), 0xf28b82),
            State::Cancelled => (format!("Cancelled · {secs:.1}s"), MUTED),
        };
        column()
            .flex_shrink_0()
            .gap_1()
            .pb_3()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .gap_2()
                    .child(label(entry.time.clone(), MUTED).flex_none())
                    .child(label(entry.title.clone(), TEXT).min_w_0().truncate())
                    .child(label(entry.service.clone(), MUTED).flex_1().min_w_0().truncate())
                    .child(label(state, color).flex_none()),
            )
            .child(self.ai_log_part(&entry, Part::Prompt, cx))
            .child(self.ai_log_part(&entry, Part::Thinking, cx))
            .child(self.ai_log_part(&entry, Part::Reply, cx))
            .when(!entry.error.is_empty(), |card| {
                card.child(div().pl_3().text_color(rgb(0xf2a19b)).child(entry.error.clone()))
            })
    }

    fn ai_log_part(&self, entry: &Entry, part: Part, cx: &Context<Self>) -> Div {
        let (id, copy_id, name, color) = match part {
            Part::Prompt => ("ai-log-prompt", "ai-log-copy-prompt", "Prompt", MUTED),
            Part::Thinking => ("ai-log-thinking", "ai-log-copy-thinking", "Thinking", AI),
            Part::Reply => ("ai-log-reply", "ai-log-copy-reply", "Reply", TEAL),
        };
        let text = entry.text(part);
        if text.is_empty() {
            let missing = part == Part::Thinking && entry.state == State::Done;
            return div().when(missing, |line| {
                line.child(label("The model did not share any thinking.", MUTED).px_2())
            });
        }
        let key = (entry.id, part);
        // The prompt is long and already known, so it starts closed.
        let open = (part != Part::Prompt) != self.ai_log_toggled.contains(&key);
        let copied = text.to_owned();
        column()
            .gap_1()
            .child(
                row()
                    .gap_2()
                    .child(
                        simple(
                            (id, entry.id as usize),
                            format!("{} {name}", if open { "▾" } else { "▸" }),
                            cx,
                            move |app| {
                                if !app.ai_log_toggled.remove(&key) {
                                    app.ai_log_toggled.insert(key);
                                }
                            },
                        )
                        .text_color(rgb(color)),
                    )
                    .child(label(format!("{} characters", text.chars().count()), MUTED).text_size(crate::tpx(11.)))
                    .child(
                        button((copy_id, entry.id as usize), "Copy", cx, move |app, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                            app.notice = format!("Copied {}", name.to_lowercase());
                            app.error = false;
                            cx.notify();
                        })
                        .text_size(crate::tpx(11.))
                        .text_color(rgb(MUTED)),
                    ),
            )
            .when(open, |section| {
                section.child(
                    div()
                        .ml_3()
                        .pl_3()
                        .border_l_2()
                        .border_color(rgb(color))
                        .when(part == Part::Prompt, |text| text.font_family(crate::terminal_font()))
                        .text_color(rgb(if part == Part::Reply { TEXT } else { 0xb9c1d1 }))
                        .child(text.trim().to_owned()),
                )
            })
    }
}
