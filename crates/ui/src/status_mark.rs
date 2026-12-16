//! Small static marks remain distinct by shape as well as color, including with reduced motion.
use gpui::{AnyElement, App, IntoElement, div, prelude::*, px};
use herdr_design::{Color, Icon, Palette};
use herdr_workspace::status::ProgramState;

use crate::state::UiTheme;

pub fn label(state: Option<&ProgramState>) -> &str {
    match state {
        Some(ProgramState::Other(word)) if !word.is_empty() => word,
        Some(state) => state.label(),
        None => "Unknown",
    }
}

pub fn color(state: Option<&ProgramState>, palette: &Palette) -> Color {
    match state {
        Some(ProgramState::Working) => palette.working,
        Some(ProgramState::Blocked) => palette.warning,
        Some(ProgramState::Done) => palette.success,
        Some(ProgramState::Error) => palette.danger,
        Some(ProgramState::Idle) => palette.idle,
        _ => palette.tertiary,
    }
}

pub fn render(state: Option<&ProgramState>, theme: &UiTheme, cx: &App) -> AnyElement {
    let tint = color(state, &theme.palette);
    let animate = theme.window_active && !cx.reduce_motion();
    let mark = match state {
        Some(ProgramState::Working) if animate => {
            crate::motion::spinner(tint, px(12.)).into_any_element()
        }
        Some(ProgramState::Working) => Icon::Loader.svg(tint).size(px(12.)).into_any_element(),
        Some(ProgramState::Blocked) if animate => div()
            .relative()
            .size(px(14.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                crate::motion::pulse_halo(tint, px(14.))
                    .absolute()
                    .inset_0(),
            )
            .child(
                div()
                    .relative()
                    .size(px(6.))
                    .rounded_full()
                    .bg(gpui::Hsla::from(tint)),
            )
            .into_any_element(),
        Some(ProgramState::Blocked) => div()
            .size(px(12.))
            .rounded_full()
            .bg(gpui::Hsla::from(tint.alpha(0.18)))
            .flex()
            .items_center()
            .justify_center()
            .child(div().size(px(6.)).rounded_full().bg(gpui::Hsla::from(tint)))
            .into_any_element(),
        Some(ProgramState::Idle) => div()
            .size(px(7.))
            .rounded_full()
            .border(px(1.25))
            .border_color(tint)
            .into_any_element(),
        Some(ProgramState::Done) => div()
            .size(px(7.))
            .rounded_full()
            .bg(gpui::Hsla::from(tint))
            .into_any_element(),
        Some(ProgramState::Error) => Icon::TriangleAlert
            .svg(tint)
            .size(px(12.))
            .into_any_element(),
        _ => div()
            .size(px(3.))
            .rounded_full()
            .bg(gpui::Hsla::from(tint))
            .into_any_element(),
    };
    div()
        .id("program-state-mark")
        .role(gpui::Role::Image)
        .aria_label(label(state).to_owned())
        .size(px(14.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(mark)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_preserve_future_program_states() {
        assert_eq!(label(None), "Unknown");
        assert_eq!(label(Some(&ProgramState::Blocked)), "Waiting for reply");
        assert_eq!(
            label(Some(&ProgramState::Other("reviewing".into()))),
            "reviewing"
        );
    }
    #[test]
    fn errors_are_distinct_from_waiting() {
        let p = UiTheme::default().palette;
        assert_eq!(color(Some(&ProgramState::Error), &p), p.danger);
        assert_eq!(color(Some(&ProgramState::Blocked), &p), p.warning);
    }
}
