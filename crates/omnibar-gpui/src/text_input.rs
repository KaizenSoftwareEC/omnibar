//! Minimal single-line text field for the GPUI shell (T9 slice).
//!
//! GPUI core ships no input widget, so this is a small hand-rolled field:
//! focus tracking, character/backspace handling, Ctrl/Cmd+V paste and an
//! optional mask for secrets. IME/dead-key composition and text selection
//! are deliberately out of scope here (a component library would own
//! those); secrets and codes typed/pasted plainly work today.

use gpui::{
    div, rgb, App, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
};

const FIELD_BG: u32 = 0x0d0f14;
const FIELD_BORDER: u32 = 0x313342;
const FIELD_BORDER_FOCUSED: u32 = 0x7fb4ca;
const TEXT: u32 = 0xf3f6f9;
const TEXT_DIM: u32 = 0x5c6170;

pub struct TextField {
    id: SharedString,
    focus: FocusHandle,
    pub text: String,
    placeholder: String,
    masked: bool,
}

impl TextField {
    pub fn new(
        cx: &mut App,
        id: impl Into<SharedString>,
        placeholder: String,
        initial: String,
        masked: bool,
    ) -> Self {
        Self {
            id: id.into(),
            focus: cx.focus_handle(),
            text: initial,
            placeholder,
            masked,
        }
    }

    pub fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.text = text;
        cx.notify();
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.contains_focused(window, cx);
        let (display, dim) = if self.text.is_empty() {
            (self.placeholder.clone(), true)
        } else if self.masked {
            ("•".repeat(self.text.chars().count()), false)
        } else {
            (self.text.clone(), false)
        };
        let shown = if focused {
            format!("{display}▋")
        } else {
            display
        };

        div()
            .id(self.id.clone())
            .flex_1()
            .px_2()
            .py_1()
            .bg(rgb(FIELD_BG))
            .border_1()
            .border_color(rgb(if focused {
                FIELD_BORDER_FOCUSED
            } else {
                FIELD_BORDER
            }))
            .rounded_md()
            .cursor_text()
            .track_focus(&self.focus)
            .on_click(cx.listener(|this, _event, window, cx| {
                this.focus.focus(window, cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                let ks = &event.keystroke;
                let modified = ks.modifiers.control || ks.modifiers.platform;
                if modified && ks.key == "v" {
                    if let Some(pasted) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        this.text.push_str(pasted.trim());
                        cx.notify();
                    }
                    return;
                }
                if modified {
                    return;
                }
                match ks.key.as_str() {
                    "backspace" => {
                        this.text.pop();
                    }
                    "enter" | "return" | "escape" | "tab" => {}
                    _ => {
                        if let Some(chars) = &ks.key_char {
                            this.text.push_str(chars);
                        }
                    }
                }
                cx.notify();
            }))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(if dim { TEXT_DIM } else { TEXT }))
                    .child(shown),
            )
    }
}
