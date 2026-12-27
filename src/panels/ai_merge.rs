//! The review of what the AI wants to do with the conflicts of a merge or rebase.

use crate::ai_merge::{Change, Confidence, FilePlan};
use crate::app::ai_merge_actions::count;
use super::*;
use crate::workspace::consume_popup_card_clicks;
use gpui::{div, Stateful, Window};

const OURS: u32 = 0x9ad7a5;
const THEIRS: u32 = 0x9cbcff;
const RESULT: u32 = 0xe3d5ff;
/// Enough to judge an answer. The conflict editor shows the rest.
const SHOWN_LINES: usize = 80;

fn code_block<'a>(title: &str, lines: impl ExactSizeIterator<Item = &'a str>, color: u32, background: u32) -> Div {
    let hidden = lines.len().saturating_sub(SHOWN_LINES);
    let empty = lines.len() == 0;
    column()
        .w_full()
        .bg(rgb(background))
        .rounded_sm()
        .px_2()
        .py_1()
        .child(label(title.to_owned(), MUTED).text_size(crate::tpx(10.)))
        .when(empty, |block| block.child(label("(nothing)", MUTED).text_size(crate::tpx(11.))))
        .children(lines.take(SHOWN_LINES).map(|line| {
            let line = if line.is_empty() { " ".to_owned() } else { syntax::expand_tabs(line, 4) };
            label(line, color).font_family(crate::code_font()).text_size(crate::tpx(11.)).whitespace_normal()
        }))
        .when(hidden > 0, |block| block.child(label(format!("… {} more", count(hidden, "line")), MUTED).text_size(crate::tpx(11.))))
}

fn badge(text: &str, color: u32) -> Div {
    label(text.to_owned(), color).px_1p5().rounded_sm().bg(rgb(0x2a303c)).text_size(crate::tpx(10.5)).flex_shrink_0()
}

fn lines(text: &str) -> std::vec::IntoIter<&str> {
    text.lines().collect::<Vec<_>>().into_iter()
}

impl App {
    /// The button that starts, cancels, or reopens an AI resolution.
    pub(crate) fn ai_merge_button(&self, id: &'static str, cx: &Context<Self>) -> Stateful<Div> {
        let text = if self.ai_merge_running() {
            "✦ Cancel AI"
        } else if self.ai_merge_plan().is_some() {
            "✦ Review AI plan"
        } else {
            "✦ Resolve with AI"
        };
        let waiting = self.ai_busy && !self.ai_merge_running();
        outlined(simple(id, text, cx, App::toggle_ai_merge), false)
            .flex_shrink_0()
            .text_size(crate::tpx(11.))
            .text_color(rgb(if waiting { MUTED } else { 0xd6bcfa }))
    }

    pub(crate) fn ai_merge_modal(&self, track_focus: bool, window: &Window, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let plan = self.ai_merge_plan().filter(|_| self.ai_merge.open)?;
        let size = window.viewport_size();
        let selected = plan.files.iter().filter(|file| file.selected).count();
        let covers_all = self.ai_merge_covers_all();
        let busy = self.task.is_some();
        let can_continue = self.repo.pending_operation.is_some();
        let remaining = plan.left.len() + plan.files.iter().filter(|file| !file.selected && !file.is_follow_up()).count();
        let action = |button: Stateful<Div>, enabled: bool| {
            button
                .px_3()
                .h(crate::room(28.))
                .rounded_sm()
                .border_1()
                .bg(rgb(if enabled { 0x245238 } else { 0x26313d }))
                .border_color(rgb(if enabled { GREEN } else { BORDER }))
                .text_color(rgb(if enabled { 0xffffff } else { MUTED }))
        };
        let close = |app: &mut App| app.ai_merge.open = false;
        let card = column()
            .w(px((f32::from(size.width) - 80.).min(980.)))
            .max_h(px((f32::from(size.height) - 80.).max(300.)))
            .bg(rgb(0x1f242d))
            .border_1()
            .border_color(rgb(0x414a5c))
            .rounded_lg()
            .shadow_lg()
            .overflow_hidden()
            .child(
                row()
                    .px_5()
                    .py_3()
                    .gap_3()
                    .flex_shrink_0()
                    .bg(rgb(0x252b36))
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(label("✦ Review AI resolutions", 0xd6bcfa).text_size(crate::tpx(14.5)).font_weight(gpui::FontWeight::SEMIBOLD).flex_shrink_0())
                    .child(label(plan.step.clone(), MUTED).text_size(crate::tpx(11.5)).truncate().flex_1().min_w_0())
                    .child(simple("ai-merge-close", "✕", cx, close).text_color(rgb(MUTED))),
            )
            .child(
                column()
                    .id("ai-merge-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_5()
                    .py_4()
                    .gap_3()
                    .when(!plan.summary.is_empty(), |body| body.child(label(plan.summary.clone(), TEXT).text_size(crate::tpx(12.5)).whitespace_normal()))
                    .when(!plan.shortened.is_empty(), |body| {
                        body.child(super::modals::ai_warning(
                            "ai-merge-shortened",
                            format!(
                                "Not everything fitted, so the AI saw only a part of: {}. To send more, choose a larger Max Diff Size or a model with a larger context in Preferences → AI.",
                                ai::name_some(&plan.shortened, "section"),
                            ),
                        ))
                    })
                    .children(plan.files.iter().enumerate().map(|(index, file)| self.ai_merge_file(index, file, cx)))
                    .when(!plan.left.is_empty(), |body| {
                        body.child(
                            column()
                                .p_3()
                                .gap_1()
                                .rounded_md()
                                .bg(rgb(0x3a2f1d))
                                .child(label("Not resolved. These are left for you:", 0xf2c97d).text_size(crate::tpx(12.)))
                                .children(plan.left.iter().map(|(path, reason)| {
                                    label(format!("{path}: {reason}"), 0xf2c97d).text_size(crate::tpx(11.5)).whitespace_normal()
                                })),
                        )
                    })
                    .when(!plan.opened.is_empty(), |body| {
                        body.child(
                            column()
                                .debug_selector(|| "ai-merge-opened".into())
                                .gap_1()
                                .child(label("Earlier commits the AI opened, which were sent to your AI service:", MUTED).text_size(crate::tpx(11.5)))
                                .children(plan.opened.iter().map(|name| {
                                    label(name.clone(), 0x9cd6ff).font_family(crate::code_font()).text_size(crate::tpx(11.)).whitespace_normal()
                                })),
                        )
                    }),
            )
            .child(
                row()
                    .px_5()
                    .py_2()
                    .gap_2()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(div().flex_1().min_w_0().child(self.input(
                        Field::AiMergeGuidance,
                        "Tell the AI what to do differently, such as: keep the new error messages",
                        &self.ai_merge.guidance,
                        cx,
                    )))
                    .child(outlined(simple("ai-merge-again", "Ask again", cx, App::ask_ai_merge_again), false).px_3().h(crate::room(28.))),
            )
            .child(
                row()
                    .px_5()
                    .py_3()
                    .gap_2()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        label(
                            if remaining == 0 { "Applying saves and stages these files.".into() } else { format!("{} will still need you.", count(remaining, "file")) },
                            MUTED,
                        )
                        .text_size(crate::tpx(11.5)),
                    )
                    .child(spacer())
                    .child(outlined(simple("ai-merge-cancel", "Close", cx, close).px_3().h(crate::room(28.)), false))
                    .child(action(
                        simple("ai-merge-apply", format!("Apply {}", count(selected, "file")), cx, |app| app.apply_ai_merge(false)),
                        !busy && selected > 0,
                    ))
                    .when(can_continue, |buttons| {
                        buttons.child(action(
                            simple("ai-merge-apply-continue", "Apply & Continue", cx, |app| app.apply_ai_merge(true)),
                            !busy && covers_all,
                        ))
                    }),
            );
        Some(
            self.popup_backdrop("ai-merge-backdrop", track_focus, close, cx)
                .bg(gpui::rgba(0x090b10aa))
                .flex()
                .items_center()
                .justify_center()
                .child(consume_popup_card_clicks(card)),
        )
    }

    pub(crate) fn ask_ai_merge_again(&mut self) {
        if self.ai_merge.guidance.trim().is_empty() {
            self.notice = "Write what the AI should do differently first.".into();
            self.error = true;
            return;
        }
        self.start_ai_merge(true);
    }

    fn ai_merge_file(&self, index: usize, file: &FilePlan, cx: &Context<Self>) -> Div {
        let path = file.path.clone();
        let (confidence, color) = match file.confidence {
            Confidence::High => ("High confidence", GREEN),
            Confidence::Medium => ("Medium confidence", 0xf2c97d),
            Confidence::Low => ("Low confidence, check closely", 0xff8888),
        };
        let mut body = column().gap_2().pt_1();
        match &file.change {
            Change::Conflicts { answers, edits, .. } => {
                for (number, answer) in answers.iter().enumerate() {
                    body = body
                        .child(
                            row()
                                .gap_2()
                                .child(label(format!("Conflict {} of {}", number + 1, answers.len()), TEXT).text_size(crate::tpx(11.5)))
                                .child(badge(answer.origin(), RESULT)),
                        )
                        .child(
                            row()
                                .w_full()
                                .items_start()
                                .gap_2()
                                .child(div().flex_1().min_w_0().child(code_block("CURRENT (OURS)", answer.ours.iter().map(String::as_str), OURS, 0x18211c)))
                                .child(div().flex_1().min_w_0().child(code_block("INCOMING (THEIRS)", answer.theirs.iter().map(String::as_str), THEIRS, 0x181e2a))),
                        )
                        .child(code_block("RESULT", answer.result.iter().map(String::as_str), RESULT, 0x231f30));
                }
                body = body.children(edits.iter().map(edit_view));
            }
            Change::Side { side, theirs } => {
                let (ours, theirs_text) = (("CURRENT (OURS)", &side.ours), ("INCOMING (THEIRS)", &side.theirs));
                let (taken, dropped) = if *theirs { (theirs_text, ours) } else { (ours, theirs_text) };
                body = body
                    .child(code_block(&format!("TAKE {}", taken.0), lines(taken.1), RESULT, 0x231f30))
                    .child(code_block(&format!("DROP {}", dropped.0), lines(dropped.1), MUTED, 0x181e2a));
            }
            Change::FollowUp { edits, .. } => body = body.children(edits.iter().map(edit_view)),
        }
        column()
            .p_3()
            .gap_1p5()
            .rounded_md()
            .bg(rgb(0x181c24))
            .border_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .gap_2()
                    .child(checkbox(("ai-merge-file", index), file.selected, "", cx, move |app| {
                        if let Some(file) = app.ai_merge.plan.as_mut().and_then(|plan| plan.files.get_mut(index)) {
                            file.selected = !file.selected;
                        }
                    }))
                    .child(label(file.path.clone(), 0x9cd6ff).font_family(crate::code_font()).text_size(crate::tpx(12.)).truncate().flex_1().min_w_0())
                    .when(file.is_follow_up(), |header| header.child(badge("Change outside the conflicts", 0xf2c97d)))
                    .when(!file.is_follow_up(), |header| header.child(badge(confidence, color)))
                    .when(matches!(file.change, Change::Conflicts { .. }), |header| {
                        header.child(
                            outlined(simple(("ai-merge-edit", index), "Edit…", cx, move |app| app.edit_ai_resolution(&path)), false)
                                .flex_shrink_0()
                                .text_size(crate::tpx(11.)),
                        )
                    }),
            )
            // Each edit gives its own reason.
            .when(!file.why.is_empty() && !file.is_follow_up(), |card| {
                card.child(label(file.why.clone(), TEXT).text_size(crate::tpx(12.)).whitespace_normal())
            })
            .child(body)
    }
}

fn edit_view(edit: &crate::ai_merge::Edit) -> Div {
    column()
        .gap_1()
        .child(label("Change outside the conflicts", TEXT).text_size(crate::tpx(11.5)))
        .when(!edit.why.trim().is_empty(), |view| view.child(label(edit.why.trim().to_owned(), MUTED).text_size(crate::tpx(11.5)).whitespace_normal()))
        .child(code_block("BEFORE", lines(&edit.find), 0xffb3b3, 0x2a1b1e))
        .child(code_block("AFTER", lines(&edit.replace), OURS, 0x18211c))
}
