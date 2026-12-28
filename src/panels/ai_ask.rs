//! The box for a question about the repository, and the bar below a conversation.

use super::*;
use crate::ai_answers::AiAnswer;

const EXAMPLES: [&str; 3] = [
    "How is this project organized, and where should I start reading?",
    "What changed recently, and why?",
    "What do my uncommitted changes do, and what could they break?",
];

impl App {
    pub(crate) fn ai_question_modal(&self, cx: &Context<Self>) -> Div {
        let config = &self.session.preferences.ai;
        let sent = if config.provider.is_agent() {
            format!("{} reads this folder with its own tools, including files that Git does not track, and sees your uncommitted changes and earlier commits.", config.provider.label())
        } else {
            format!(
                "The AI searches and reads the files that Git tracks, your uncommitted changes to them, and earlier commits. What it opens is sent to {}.",
                if config.provider == crate::ai::AiProvider::OpenAiCompatible { &config.endpoint } else { config.provider.label() },
            )
        };
        column()
            .w(crate::room(680.))
            .max_w(gpui::relative(0.96))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_4()
            .gap_3()
            .child(
                row()
                    .child(label(format!("Ask About {}", crate::git::name(&self.repo.root)), TEXT).text_size(crate::tpx(18.)).truncate())
                    .child(spacer())
                    .child(simple("close-ai-question", "×", cx, |app| app.ai_ask_open = false)),
            )
            .child(
                row()
                    .gap_2()
                    .child(
                        self.input(Field::AiQuestion, "Such as: where are the settings saved?", &self.ai_question, cx)
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(outlined(
                        button("send-ai-question", "Ask", cx, |app, _, cx| app.ask_codebase_ai(false, cx)),
                        !self.ai_question.trim().is_empty() && !self.ai_busy,
                    )),
            )
            .when(self.ai_question.is_empty(), |modal| {
                modal.child(column().gap_1().children(EXAMPLES.into_iter().enumerate().map(|(index, example)| {
                    simple(("ai-question-example", index), example, cx, move |app| {
                        app.ai_question = example.into();
                        app.editing = Some(Field::AiQuestion);
                        app.cursor = example.len();
                        app.selection_anchor = app.cursor;
                    })
                    .debug_selector(move || format!("ai-question-example-{index}"))
                    .px_2()
                    .text_size(crate::tpx(12.))
                    .text_color(rgb(TEAL))
                })))
            })
            .child(label(sent, MUTED).text_size(crate::tpx(11.)).whitespace_normal())
    }

    /// The files that a conversation names, and the box for the next question.
    pub(super) fn ai_talk_bar(&self, answer: &AiAnswer, width: f32, cx: &Context<Self>) -> Div {
        let here = self.ai_talk().is_some();
        column().flex_shrink_0().items_center().child(
            column()
                .w(px(width))
                .gap_2()
                .when(here && !answer.files.is_empty(), |bar| {
                    bar.child(
                        row()
                            .flex_wrap()
                            .gap_1p5()
                            .child(label("Files in this answer", MUTED).text_size(crate::tpx(11.)))
                            .children(answer.files.iter().enumerate().map(|(index, (path, line))| {
                                let (target, line) = (path.clone(), *line);
                                let name = if line == 0 { path.clone() } else { format!("{path}:{line}") };
                                outlined(simple(("ai-answer-file", index), name, cx, move |app| app.open_file_at(&target, line)), false)
                                    .debug_selector(move || format!("ai-answer-file-{index}"))
                                    .px_2()
                                    .h(crate::room(22.))
                                    .text_size(crate::tpx(11.))
                                    .font_family(crate::code_font())
                            })),
                    )
                })
                .child(if here {
                    row()
                        .gap_2()
                        .child(
                            self.input(Field::AiFollowUp, "Ask a follow-up question…", &self.ai_follow_up, cx)
                                .flex_1()
                                .min_w_0(),
                        )
                        .child(outlined(
                            button("send-ai-follow-up", if self.ai_busy { "Working…" } else { "Ask" }, cx, |app, _, cx| app.ask_codebase_ai(true, cx)),
                            !self.ai_follow_up.trim().is_empty() && !self.ai_busy,
                        ))
                } else {
                    row().child(label(format!("Open {} to go on with this conversation.", crate::git::name(&answer.repo)), MUTED))
                }),
        )
    }
}
