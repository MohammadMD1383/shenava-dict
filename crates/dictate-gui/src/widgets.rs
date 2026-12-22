use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Success,
    Warning,
    Danger,
    Neutral,
    Accent,
}

pub fn card(
    theme: Theme,
    title: impl Into<SharedString>,
    subtitle: Option<&str>,
    body: impl IntoElement,
) -> Div {
    let mut header = div().flex().flex_col().gap(px(2.0)).child(
        div()
            .text_sm()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme.text)
            .child(title.into()),
    );

    if let Some(sub) = subtitle {
        header = header.child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(sub.to_string()),
        );
    }

    div()
        .w_full()
        .min_w(px(0.0))
        .rounded(px(12.0))
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.border)
        .p(px(18.0))
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(header)
        .child(body)
}

pub fn setting_row(
    theme: Theme,
    label: impl Into<SharedString>,
    description: impl Into<SharedString>,
    control: AnyElement,
) -> Div {
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .py(px(6.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme.text)
                        .child(label.into()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(description.into()),
                ),
        )
        .child(div().flex_shrink_0().child(control))
}

pub fn btn(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    disabled: bool,
    theme: Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let (bg, hover_bg, text_col, border_col) = match variant {
        ButtonVariant::Primary => (
            theme.accent,
            theme.accent_hover,
            theme.accent_text,
            theme.accent,
        ),
        ButtonVariant::Secondary => (theme.elevated_bg, theme.border, theme.text, theme.border),
        ButtonVariant::Ghost => (
            gpui::transparent_black(),
            theme.elevated_bg,
            theme.text_muted,
            gpui::transparent_black(),
        ),
        ButtonVariant::Danger => (theme.danger_bg, theme.danger, theme.danger, theme.danger),
    };

    let base = div()
        .id(id.into())
        .flex_shrink_0()
        .whitespace_nowrap()
        .px(px(14.0))
        .py(px(7.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(border_col)
        .bg(bg)
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(text_col)
        .flex()
        .items_center()
        .justify_center()
        .child(label.into());

    if disabled {
        base.opacity(0.45).into_any_element()
    } else {
        base.cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(on_click)
            .into_any_element()
    }
}

pub fn toggle_switch(
    id: impl Into<gpui::ElementId>,
    checked: bool,
    theme: Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let track_bg = if checked {
        theme.accent
    } else {
        theme.elevated_bg
    };
    let border = if checked { theme.accent } else { theme.border };
    let knob_bg = if checked {
        theme.accent_text
    } else {
        theme.text_muted
    };

    div()
        .id(id.into())
        .flex_shrink_0()
        .w(px(42.0))
        .h(px(24.0))
        .p(px(2.0))
        .rounded(px(12.0))
        .bg(track_bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .when(checked, |d| d.justify_end())
        .when(!checked, |d| d.justify_start())
        .cursor_pointer()
        .on_click(on_click)
        .child(div().w(px(18.0)).h(px(18.0)).rounded(px(9.0)).bg(knob_bg))
        .into_any_element()
}

pub fn segmented<T: Clone + PartialEq + 'static>(
    id_prefix: &str,
    options: &[(&str, T)],
    active: &T,
    theme: Theme,
    on_select: impl Fn(&T, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let cb = Rc::new(on_select);
    let mut row = div()
        .p(px(3.0))
        .rounded(px(9.0))
        .bg(theme.input_bg)
        .border_1()
        .border_color(theme.border)
        .flex()
        .flex_row()
        .flex_nowrap()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.0));

    for (idx, (label, val)) in options.iter().enumerate() {
        let is_active = val == active;
        let val_clone = val.clone();
        let cb = Rc::clone(&cb);
        let label_s = (*label).to_string();
        let item_id: SharedString = format!("{id_prefix}-{idx}").into();

        row = row.child(
            div()
                .id(item_id)
                .flex_shrink_0()
                .whitespace_nowrap()
                .px(px(11.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .text_xs()
                .font_weight(if is_active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .bg(if is_active {
                    theme.accent
                } else {
                    gpui::transparent_black()
                })
                .text_color(if is_active {
                    theme.accent_text
                } else {
                    theme.text_muted
                })
                .cursor_pointer()
                .when(!is_active, |d| d.hover(|s| s.bg(theme.elevated_bg)))
                .on_click(move |_, window, cx| cb(&val_clone, window, cx))
                .child(label_s),
        );
    }

    row.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub fn stepper(
    id_prefix: &str,
    value: u64,
    min: u64,
    max: u64,
    step: u64,
    display: impl Into<SharedString>,
    theme: Theme,
    on_change: impl Fn(&u64, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let dec_id: SharedString = format!("{id_prefix}-dec").into();
    let inc_id: SharedString = format!("{id_prefix}-inc").into();
    let cb = Rc::new(on_change);
    let cb_dec = Rc::clone(&cb);
    let cb_inc = cb;

    let can_dec = value > min;
    let can_inc = value < max;

    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(btn(
            dec_id,
            "−",
            ButtonVariant::Secondary,
            !can_dec,
            theme,
            move |_, window, cx| {
                let next = value.saturating_sub(step).max(min);
                cb_dec(&next, window, cx);
            },
        ))
        .child(
            div()
                .min_w(px(74.0))
                .whitespace_nowrap()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(theme.input_bg)
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.text)
                .flex()
                .justify_center()
                .child(display.into()),
        )
        .child(btn(
            inc_id,
            "+",
            ButtonVariant::Secondary,
            !can_inc,
            theme,
            move |_, window, cx| {
                let next = value.saturating_add(step).min(max);
                cb_inc(&next, window, cx);
            },
        ))
        .into_any_element()
}

pub fn badge(label: impl Into<SharedString>, tone: BadgeTone, theme: Theme) -> AnyElement {
    let (bg, fg) = match tone {
        BadgeTone::Success => (theme.success_bg, theme.success),
        BadgeTone::Warning => (theme.warning_bg, theme.warning),
        BadgeTone::Danger => (theme.danger_bg, theme.danger),
        BadgeTone::Neutral => (theme.elevated_bg, theme.text_muted),
        BadgeTone::Accent => (theme.accent_bg, theme.accent),
    };

    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .px(px(9.0))
        .py(px(3.0))
        .rounded(px(999.0))
        .bg(bg)
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(label.into())
        .into_any_element()
}

pub fn keycap(label: impl Into<SharedString>, theme: Theme) -> AnyElement {
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .px(px(11.0))
        .py(px(5.0))
        .rounded(px(7.0))
        .bg(theme.elevated_bg)
        .border_1()
        .border_color(theme.border)
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(theme.text)
        .child(label.into())
        .into_any_element()
}
