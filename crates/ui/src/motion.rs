//! Centralized motion primitives: GPU-composited SVG loops, spring physics,
//! and one-shot ease-out entrances that automatically respect `cx.reduce_motion()`.
use std::time::Duration;

use gpui::{
    Animation, AnimationElement, AnimationExt as _, Div, Easing, ElementId, Hsla, IntoElement,
    Pixels, SharedString, SpringConfig, Styled, Svg, TimedTransformation, Transformation, div,
    ease_out_quint, prelude::*, px, size,
};
use herdr_design::{Color, Icon};

pub const SPIN_PERIOD: Duration = Duration::from_secs(1);
pub const PULSE_PERIOD: Duration = Duration::from_millis(1600);
pub const CURSOR_BLINK_PERIOD: Duration = Duration::from_millis(1200);
pub const OVERLAY_ENTER: Duration = Duration::from_millis(160);
pub const POPOVER_ENTER: Duration = Duration::from_millis(120);
pub const TOAST_ENTER: Duration = Duration::from_millis(180);
pub const DRAWER_ENTER: Duration = Duration::from_millis(140);

pub const TOGGLE_SPRING: SpringConfig = SpringConfig::new(450.0, 42.0, 1.0);
pub const CHEVRON_SPRING: SpringConfig = SpringConfig::new(400.0, 36.0, 1.0);

const PULSE_HALO_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><circle cx="12" cy="12" r="11" fill="currentColor"/></svg>"#;

/// Continuous 1-turn/sec clockwise rotation composited directly in the GPU scene graph.
pub fn spin() -> TimedTransformation {
    TimedTransformation::rotation(SPIN_PERIOD, Transformation::default())
}

/// Expanding, fading ring pulse for attention/blocked status indicators.
pub fn pulse_halo_transform() -> TimedTransformation {
    TimedTransformation::new(PULSE_PERIOD)
        .from(Transformation::scale(size(0.45, 0.45)).with_alpha(0.42))
        .to(Transformation::scale(size(1.0, 1.0)).with_alpha(0.0))
        .with_scale_easing(Easing::EaseOutQuint)
        .with_alpha_easing(Easing::Linear)
}

/// Spinning `Icon::Loader` composited without per-frame view rebuilds.
pub fn spinner(tint: impl Into<Hsla>, diameter: Pixels) -> Svg {
    spinning_icon(Icon::Loader, tint, diameter)
}

/// Any monochrome icon spinning clockwise at [`SPIN_PERIOD`].
pub fn spinning_icon(icon: Icon, tint: impl Into<Hsla>, diameter: Pixels) -> Svg {
    icon.svg(tint)
        .size(diameter)
        .flex_shrink_0()
        .with_timed_transformation(spin())
}

/// Soft expanding halo behind a blocked/waiting dot.
pub fn pulse_halo(tint: impl Into<Hsla>, diameter: Pixels) -> Svg {
    gpui::svg()
        .data(PULSE_HALO_SVG)
        .size(diameter)
        .flex_shrink_0()
        .text_color(tint)
        .with_timed_transformation(pulse_halo_transform())
}

/// Inline spinner paired with a status message.
pub fn loading_row(spinner_tint: Color, text_color: Color, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(spinner(spinner_tint, px(13.)))
        .child(
            div()
                .text_size(px(12.))
                .text_color(text_color)
                .child(text.into()),
        )
}

/// One-shot opacity fade-in for drawers adjacent to terminals (avoids width/layout churn).
pub fn enter_fade<E: Styled + IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    duration: Duration,
) -> AnimationElement<E> {
    el.with_animation(
        id,
        Animation::new(duration).with_easing(ease_out_quint()),
        |el, delta| {
            if delta < 0.999 {
                el.opacity(delta.clamp(0.0, 1.0))
            } else {
                el
            }
        },
    )
}

/// One-shot fade + top-margin slide-in for modals, popovers, and top-anchored surfaces.
pub fn enter_slide_y<E: Styled + IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    duration: Duration,
    offset_y: f32,
) -> AnimationElement<E> {
    el.with_animation(
        id,
        Animation::new(duration).with_easing(ease_out_quint()),
        move |el, delta| {
            if delta < 0.999 {
                el.opacity(delta.clamp(0.0, 1.0))
                    .mt(px(offset_y * (1.0 - delta)))
            } else {
                el
            }
        },
    )
}

/// One-shot fade + bottom-margin slide-in for bottom-anchored surfaces.
pub fn enter_slide_bottom<E: Styled + IntoElement + 'static>(
    el: E,
    id: impl Into<ElementId>,
    duration: Duration,
    offset_y: f32,
) -> AnimationElement<E> {
    el.with_animation(
        id,
        Animation::new(duration).with_easing(ease_out_quint()),
        move |el, delta| {
            if delta < 0.999 {
                el.opacity(delta.clamp(0.0, 1.0))
                    .mb(px(offset_y * (1.0 - delta)))
            } else {
                el
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::SpringState;

    #[test]
    fn timed_transformations_are_non_degenerate() {
        let static_transform: TimedTransformation = Transformation::default().into();
        assert_ne!(spin(), static_transform);
        assert_ne!(pulse_halo_transform(), static_transform);
    }

    #[test]
    fn toggle_and_chevron_springs_settle_promptly() {
        let initial = SpringState {
            position: 0.0,
            velocity: 0.0,
        };
        let max_settle = Duration::from_millis(350);
        for spring in [TOGGLE_SPRING, CHEVRON_SPRING] {
            let settle = spring.settle_time(initial, 1.0, 0.01);
            assert!(
                settle <= max_settle,
                "spring settle time {settle:?} exceeded {max_settle:?}"
            );
            let at_end = spring.step(initial, 1.0, max_settle.as_secs_f32());
            assert!((at_end.position - 1.0).abs() < 0.01);
        }
    }
}
