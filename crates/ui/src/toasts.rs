//! The controller owns delivery and expiry; this card opens or dismisses its visible toast.
use crate::{
    chrome::icon_button,
    state::{ToastItem, UiAction, UiCommandSink, UiTheme, emit},
};
use gpui::{AnyElement, App, SharedString, Window, div, prelude::*, px};
use herdr_design::Icon;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
impl Corner {
    fn parse(position: &str) -> Self {
        match position {
            "top-left" => Self::TopLeft,
            "top-right" => Self::TopRight,
            "bottom-left" => Self::BottomLeft,
            _ => Self::BottomRight,
        }
    }
    fn top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }
    fn left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }
}

pub fn render(
    toast: Option<&ToastItem>,
    theme: &UiTheme,
    sink: &UiCommandSink,
    window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let Some(toast) = toast else {
        return div().into_any_element();
    };
    let corner = Corner::parse(&toast.position);
    let p = theme.palette;
    let color = if toast.attention {
        p.warning
    } else {
        p.success
    };
    let open_sink = sink.clone();
    let viewport = window.viewport_size();
    let width = (f32::from(viewport.width) - 32.).clamp(0., 340.);
    let card = div()
        .id("toast-card")
        .occlude()
        .absolute()
        .w(px(width))
        .max_h(px((f32::from(viewport.height) - 32.).max(0.)))
        .overflow_y_scroll()
        .when(corner.top(), |d| d.top(px(16.)))
        .when(!corner.top(), |d| d.bottom(px(16.)))
        .when(corner.left(), |d| d.left(px(16.)))
        .when(!corner.left(), |d| d.right(px(16.)))
        .p(px(12.))
        .rounded(px(theme.shape.popover))
        .bg(gpui::Hsla::from(p.elevated))
        .border_1()
        .border_color(p.border)
        .shadow_lg()
        .cursor_pointer()
        .focusable()
        .text_color(p.text)
        .text_size(px(12.))
        .focus_visible(move |d| d.border_color(p.focus))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    if toast.attention {
                        Icon::Bell
                    } else {
                        Icon::Check
                    }
                    .svg(color)
                    .size(px(16.)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .text_color(color)
                        .child(toast.kind_label.clone()),
                )
                .child(icon_button(
                    "toast-dismiss",
                    Icon::X,
                    "Dismiss notification",
                    false,
                    UiAction::DismissToast,
                    theme,
                    sink,
                )),
        )
        .child(div().mt(px(4.)).child(toast.title.clone()))
        .when(!toast.body.is_empty(), |d| {
            d.child(
                div()
                    .mt(px(5.))
                    .text_color(p.secondary)
                    .child(toast.body.clone()),
            )
        })
        .child(
            div()
                .mt(px(8.))
                .text_size(px(10.))
                .text_color(p.tertiary)
                .child("Click to open"),
        )
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            emit(&open_sink, UiAction::OpenToastTarget, window, cx);
        });
    let enter_id = SharedString::from(format!(
        "toast-enter-{}-{}-{}",
        toast.pane_id, toast.title, toast.position
    ));
    if corner.top() {
        crate::motion::enter_slide_y(card, enter_id, crate::motion::TOAST_ENTER, -10.0)
            .into_any_element()
    } else {
        crate::motion::enter_slide_bottom(card, enter_id, crate::motion::TOAST_ENTER, -10.0)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_four_positions_and_unknown_fallback() {
        for (text, top, left) in [
            ("top-left", true, true),
            ("top-right", true, false),
            ("bottom-left", false, true),
            ("bottom-right", false, false),
        ] {
            let corner = Corner::parse(text);
            assert_eq!((corner.top(), corner.left()), (top, left));
        }
        assert_eq!(Corner::parse("unknown"), Corner::BottomRight);
        assert_eq!(Corner::parse(""), Corner::BottomRight);
    }
}
