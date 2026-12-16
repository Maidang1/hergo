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

/// Only states that need attention keep a mark in lists.
pub fn shows(state: Option<&ProgramState>) -> bool {
    matches!(
        state,
        Some(ProgramState::Working | ProgramState::Blocked | ProgramState::Error)
    )
}

pub fn render(state: Option<&ProgramState>, theme: &UiTheme, cx: &App) -> Option<AnyElement> {
    if !shows(state) {
        return None;
    }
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
            .child(Icon::MessageSquare.svg(tint).size(px(11.)).relative())
            .into_any_element(),
        Some(ProgramState::Blocked) => Icon::MessageSquare
            .svg(tint)
            .size(px(12.))
            .into_any_element(),
        Some(ProgramState::Idle) => Icon::Circle.svg(tint).size(px(11.)).into_any_element(),
        Some(ProgramState::Done) => Icon::Check.svg(tint).size(px(12.)).into_any_element(),
        Some(ProgramState::Error) => Icon::TriangleAlert
            .svg(tint)
            .size(px(12.))
            .into_any_element(),
        _ => Icon::Circle
            .svg(tint.alpha(0.55))
            .size(px(9.))
            .into_any_element(),
    };
    Some(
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
            .into_any_element(),
    )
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
