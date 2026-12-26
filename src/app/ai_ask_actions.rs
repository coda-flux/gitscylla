//! Asking the AI about the open repository, and going on with the conversation in the AI tab.

use crate::ai_answers::AiAnswer;
use crate::*;

/// The first words of a question, for a tab and a message.
fn short(question: &str) -> String {
    let mut words: String = question.chars().take(48).collect();
    if words.len() < question.len() {
        words = format!("{}…", words.trim_end());
    }
    words
}

impl App {
    /// Opens the box for a question.
    pub(crate) fn open_ai_question(&mut self) {
        self.error = false;
        if !self.real() {
            self.notice = "Open a repository to ask about it".into();
            return;
        }
        if !self.session.preferences.ai.enabled {
            self.settings = true;
            self.prefs_section = "AI";
            self.notice = "Enable AI and choose a service in Preferences → AI to ask about this repository".into();
            return;
        }
        self.ai_ask_open = true;
        self.editing = Some(Field::AiQuestion);
        self.cursor = self.ai_question.len();
        // Typing replaces a question that was not sent.
        self.selection_anchor = 0;
    }

    /// The conversation in the AI tab, if it is about the open repository.
    pub(crate) fn ai_talk(&self) -> Option<&AiAnswer> {
        self.ai_result_tab.as_ref().filter(|answer| answer.talk && self.real() && answer.repo == self.repo.root)
    }

    /// Sends the question. A follow-up goes on with the conversation in the AI tab.
    pub(crate) fn ask_codebase_ai(&mut self, follow_up: bool, cx: &mut Context<Self>) {
        let typed = if follow_up { &self.ai_follow_up } else { &self.ai_question };
        let question = typed.split_whitespace().collect::<Vec<_>>().join(" ");
        if question.is_empty() || !self.real() {
            return;
        }
        let earlier = if follow_up { self.ai_talk().cloned() } else { None };
        if follow_up && earlier.is_none() {
            return;
        }
        if self.ai_is_busy() {
            self.notice = "Wait for the current AI request to finish first.".into();
            self.error = true;
            return;
        }
        self.ai_ask_open = false;
        self.editing = None;
        let root = self.repo.root.clone();
        let request = ai_ask::Request {
            root: root.clone(),
            config: self.session.preferences.ai.clone(),
            question: question.clone(),
            talk: earlier.as_ref().map(|answer| answer.text.clone()).unwrap_or_default(),
        };
        let mut answer = earlier.unwrap_or_else(|| AiAnswer { title: short(&question), repo: root, talk: true, ..Default::default() });
        self.spawn_ai_anywhere(
            "Answering your question",
            move |status| {
                let reply = ai_ask::answer(&request, &status)?;
                let start = if answer.text.is_empty() { String::new() } else { format!("{}\n\n", answer.text) };
                answer.text = format!("{start}## {question}\n\n{reply}");
                answer.files = ai_ask::named_files(&request.root, &answer.text);
                answer.at = ai_answers::now();
                Ok(answer)
            },
            move |app, result, _| match result {
                Ok(answer) => app.show_reply(answer, follow_up),
                // The question is still in its box.
                Err(error) => app.finish_ai_generation("Could not answer the question", Some(error)),
            },
            cx,
        );
    }

    fn show_reply(&mut self, answer: AiAnswer, follow_up: bool) {
        let answer = self.keep_ai_answer(answer);
        if follow_up { &mut self.ai_follow_up } else { &mut self.ai_question }.clear();
        if self.editing == Some(if follow_up { Field::AiFollowUp } else { Field::AiQuestion }) {
            (self.cursor, self.selection_anchor) = (0, 0);
        }
        if answer.repo != self.repo.root {
            let title = format!("The AI answered your question about {}", git::name(&answer.repo));
            self.finish_ai_generation(&title, None);
            self.notice = format!("{title}. Find it in Past Answers.");
            return;
        }
        self.finish_ai_generation("The AI answered your question", None);
        // A longer conversation shows its new part.
        let same = self.ai_result_tab.as_ref().is_some_and(|open| open.talk && open.id == answer.id);
        let (hidden, seen) = (self.ai_result_scroll.max_offset().height, self.ai_result_scroll.bounds().size.height);
        self.show_ai_answer(Some(answer));
        if same && follow_up && hidden > px(0.) {
            self.ai_result_scroll.set_offset(gpui::point(px(0.), px(16.) - hidden - seen));
        }
        self.activate_doc_tab(DocTab::AiResult);
    }
}
