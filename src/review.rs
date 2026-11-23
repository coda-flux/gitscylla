use crate::workspace::{column, label, row, BACKGROUND, BORDER, PANEL, TEXT};
use gpui::{
    div, point, prelude::*, px, rgb, size, App, Bounds, ClipboardItem, Context, FocusHandle,
    KeyDownEvent, ScrollHandle, TitlebarOptions, Window, WindowBounds, WindowOptions,
};

struct Review {
    content: ReviewContent,
    focus: FocusHandle,
}

struct ReviewContent {
    text: String,
    scroll: ScrollHandle,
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

    let bounds = Bounds::centered(None, size(px(600.), px(420.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(340.), px(220.))),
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
                    content: ReviewContent {
                        text: text.into(),
                        scroll: ScrollHandle::new(),
                    },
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
    fn replace_text(&mut self, text: &str) {
        self.text = text.into();
        self.scroll.set_offset(point(px(0.), px(0.)));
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
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .font_family("Menlo")
                    .text_size(px(12.))
                    .child(self.content.text.clone()),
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
        let mut content = ReviewContent {
            text: "First review\n".repeat(100),
            scroll: ScrollHandle::new(),
        };
        content.scroll.set_offset(point(px(0.), px(-300.)));
        let replacement = "Second review\n".repeat(100);

        content.replace_text(&replacement);

        assert_eq!(content.text, replacement);
        assert_eq!(content.scroll.offset(), point(px(0.), px(0.)));
    }
}
