use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, PromptResponse, Render, Role,
    SharedString, Window, div, prelude::*, px, rgb, rgba,
};
use momo_ui::{
    row,
    theme::{BLUSH, COCOA, HONEY, text},
    tray,
};

// The browser has no native GPUI prompt or system font. Use the editor's loaded kit.
pub(super) fn install(cx: &mut App) {
    cx.set_prompt_builder(|_, message, detail, actions, handle, window, cx| {
        let view = cx.new(|cx| Prompt {
            focus: cx.focus_handle(),
            message: message.to_owned(),
            detail: detail.map(str::to_owned),
            actions: actions
                .iter()
                .map(|action| action.label().clone())
                .collect(),
        });
        handle.with_view(view, window, cx)
    });
}

struct Prompt {
    focus: FocusHandle,
    message: String,
    detail: Option<String>,
    actions: Vec<SharedString>,
}

impl EventEmitter<PromptResponse> for Prompt {}

impl Focusable for Prompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Prompt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actions = row()
            .gap(px(6.))
            .children(self.actions.iter().enumerate().map(|(index, label)| {
                row()
                    .id(index)
                    .role(Role::Button)
                    .tab_index(0)
                    .cursor_pointer()
                    .h(px(40.))
                    .px(px(10.))
                    .rounded(px(13.))
                    .when(index == 0, |s| {
                        s.bg(rgb(BLUSH)).border_2().border_color(rgb(COCOA))
                    })
                    .focus_visible(|s| s.bg(rgb(HONEY)))
                    .hover(|s| s.bg(rgb(HONEY)))
                    .child(label.clone())
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(index))))
            }));
        div()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x5034_3b55))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                momo_ui::tab(event, window, cx);
                if event.keystroke.key == "escape" {
                    cx.emit(PromptResponse(this.actions.len() - 1));
                }
            }))
            .child(
                tray()
                    .flex_col()
                    .w((window.viewport_size().width - px(20.)).min(px(340.)))
                    .p(px(18.))
                    .gap(px(12.))
                    .text_center()
                    .child(text().text_size(px(18.)).child(self.message.clone()))
                    .children(self.detail.clone())
                    .child(actions),
            )
    }
}
