use std::sync::Arc;

use gpui::{
    ClipboardItem, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseDownEvent, ParentElement, Render, SharedString, Styled, Window, div,
    prelude::FluentBuilder, px,
};

use crate::theme::Theme;

type OnChangeCallback = Arc<dyn Fn(&str, &mut gpui::App) + Send + Sync>;

pub struct TextInput {
    value: String,
    cursor_chars: usize,
    placeholder: SharedString,
    focus_handle: FocusHandle,
    theme: Theme,
    on_change: Option<OnChangeCallback>,
}

impl TextInput {
    pub fn new(
        cx: &mut Context<Self>,
        initial: impl Into<String>,
        placeholder: impl Into<SharedString>,
        theme: Theme,
    ) -> Self {
        let value = initial.into();
        let cursor_chars = value.chars().count();
        Self {
            value,
            cursor_chars,
            placeholder: placeholder.into(),
            focus_handle: cx.focus_handle(),
            theme,
            on_change: None,
        }
    }

    pub fn set_on_change(&mut self, cb: impl Fn(&str, &mut gpui::App) + Send + Sync + 'static) {
        self.on_change = Some(Arc::new(cb));
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub fn set_value(&mut self, val: impl Into<String>, cx: &mut Context<Self>) {
        let next = val.into();
        if self.value != next {
            self.value = next;
            self.cursor_chars = self.value.chars().count();
            cx.notify();
        }
    }

    fn emit_change(&self, cx: &mut Context<Self>) {
        if let Some(cb) = &self.on_change {
            let val = self.value.clone();
            let cb = Arc::clone(cb);
            cx.defer(move |cx| cb(&val, cx));
        }
    }

    fn byte_index_at_char(s: &str, char_idx: usize) -> usize {
        s.char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(s.len())
    }

    pub fn insert_str(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let byte_idx = Self::byte_index_at_char(&self.value, self.cursor_chars);
        self.value.insert_str(byte_idx, text);
        self.cursor_chars += text.chars().count();
        true
    }

    pub fn backspace(&mut self) -> bool {
        if self.cursor_chars == 0 {
            return false;
        }
        let end_b = Self::byte_index_at_char(&self.value, self.cursor_chars);
        let start_b = Self::byte_index_at_char(&self.value, self.cursor_chars - 1);
        self.value.replace_range(start_b..end_b, "");
        self.cursor_chars -= 1;
        true
    }

    pub fn delete_forward(&mut self) -> bool {
        let len = self.value.chars().count();
        if self.cursor_chars >= len {
            return false;
        }
        let start_b = Self::byte_index_at_char(&self.value, self.cursor_chars);
        let end_b = Self::byte_index_at_char(&self.value, self.cursor_chars + 1);
        self.value.replace_range(start_b..end_b, "");
        true
    }

    pub fn move_left(&mut self) {
        if self.cursor_chars > 0 {
            self.cursor_chars -= 1;
        }
    }

    pub fn move_right(&mut self) {
        let len = self.value.chars().count();
        if self.cursor_chars < len {
            self.cursor_chars += 1;
        }
    }

    pub fn move_home(&mut self) {
        self.cursor_chars = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor_chars = self.value.chars().count();
    }

    pub fn clear_all(&mut self) -> bool {
        if self.value.is_empty() {
            return false;
        }
        self.value.clear();
        self.cursor_chars = 0;
        true
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let ctrl_or_cmd = ks.modifiers.control || ks.modifiers.platform;

        if ctrl_or_cmd {
            match ks.key.as_str() {
                "a" => {
                    if self.clear_all() {
                        self.emit_change(cx);
                    }
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                "c" => {
                    if !self.value.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(self.value.clone()));
                    }
                    cx.stop_propagation();
                    return;
                }
                "v" => {
                    if let Some(item) = cx.read_from_clipboard()
                        && let Some(text) = item.text()
                    {
                        let single_line = text.replace(['\r', '\n'], "");
                        if self.insert_str(&single_line) {
                            self.emit_change(cx);
                            cx.notify();
                        }
                    }
                    cx.stop_propagation();
                    return;
                }
                _ => return,
            }
        }

        let mut changed = false;
        match ks.key.as_str() {
            "backspace" => changed = self.backspace(),
            "delete" => changed = self.delete_forward(),
            "left" => {
                self.move_left();
                cx.notify();
                cx.stop_propagation();
                return;
            }
            "right" => {
                self.move_right();
                cx.notify();
                cx.stop_propagation();
                return;
            }
            "home" => {
                self.move_home();
                cx.notify();
                cx.stop_propagation();
                return;
            }
            "end" => {
                self.move_end();
                cx.notify();
                cx.stop_propagation();
                return;
            }
            "enter" | "escape" | "tab" => return,
            _ => {
                if !ks.modifiers.alt
                    && let Some(ch) = &ks.key_char
                    && !ch.chars().any(|c| c.is_control())
                {
                    changed = self.insert_str(ch);
                }
            }
        }

        if changed {
            self.emit_change(cx);
            cx.notify();
            cx.stop_propagation();
        }
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let t = self.theme;
        let border_col = if focused { t.border_focus } else { t.border };

        let split_b = Self::byte_index_at_char(&self.value, self.cursor_chars);
        let before = self.value[..split_b].to_string();
        let after = self.value[split_b..].to_string();

        div()
            .track_focus(&self.focus_handle)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(Self::handle_key_down))
            .w_full()
            .min_h(px(36.0))
            .px(px(12.0))
            .py(px(7.0))
            .rounded(px(8.0))
            .bg(t.input_bg)
            .border_1()
            .border_color(border_col)
            .flex()
            .items_center()
            .text_sm()
            .cursor_text()
            .child(if self.value.is_empty() && !focused {
                div()
                    .text_color(t.text_muted)
                    .child(self.placeholder.clone())
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .text_color(t.text)
                    .child(before)
                    .when(focused, |el| {
                        el.child(div().w(px(1.5)).h(px(16.0)).bg(t.accent))
                    })
                    .child(after)
                    .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn utf8_char_boundary_math() {
        let s = "سلامworld";
        assert_eq!(s.chars().count(), 9);
        let b = super::TextInput::byte_index_at_char(s, 4);
        assert_eq!(&s[..b], "سلام");
        assert_eq!(&s[b..], "world");
    }
}
