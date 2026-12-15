use super::{
    Field, card, column, heading, muted, row, segmented_item, segmented_track, text_field, toggle,
};
use crate::state::{SettingsProps, UiAction, UiCommandSink, emit};
use gpui::{AnyElement, App, Window, div, prelude::*, px};

fn delay(text: &str) -> Option<i32> {
    text.trim().parse().ok().filter(|n| (0..=3600).contains(n))
}

pub fn render(
    props: &SettingsProps,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let target = sink.clone();
    let settings = props.settings.clone();
    let delay_field = text_field(
        Field {
            id: "toast-delay".into(),
            label: "Delay in seconds · 0–3600",
            value: &props.settings.toast.delay_seconds.to_string(),
            placeholder: "1",
            disabled: props.busy,
            autofocus: false,
        },
        window,
        cx,
        move |value, window, cx| {
            if let Some(seconds) = delay(&value) {
                let mut next = settings.clone();
                next.toast.delay_seconds = seconds;
                emit(&target, UiAction::UpdateSettings(next), window, cx);
            }
        },
        None,
    );
    let delivery = segmented_track(&props.theme).children(
        [("off", "Off"), ("herdr", "In-app"), ("system", "System")]
            .into_iter()
            .map(|(mode, label)| {
                segmented_item(
                    props,
                    sink,
                    &format!("toast-{mode}"),
                    label,
                    props.settings.toast.delivery == mode,
                    |s| s.toast.delivery = mode.into(),
                )
            }),
    );
    let placement = segmented_track(&props.theme).children(
        [
            ("top-left", "Top left"),
            ("top-right", "Top right"),
            ("bottom-left", "Bottom left"),
            ("bottom-right", "Bottom right"),
        ]
        .into_iter()
        .map(|(position, label)| {
            segmented_item(
                props,
                sink,
                &format!("toast-{position}"),
                label,
                props.settings.toast.position == position,
                |s| s.toast.position = position.into(),
            )
        }),
    );
    column()
        .child(
            card(&props.theme)
                .child(
                    row()
                        .justify_between()
                        .child(
                            column()
                                .gap_1()
                                .child(heading("Agent notifications"))
                                .child(muted(
                                    &props.theme,
                                    "Choose how attention and completion reminders are delivered.",
                                )),
                        )
                        .child(delivery),
                )
                .child(toggle(
                    props,
                    sink,
                    "share-reminders",
                    "Share reminders with terminal clients",
                    props.settings.share_reminders,
                    |s| s.share_reminders = !s.share_reminders,
                )),
        )
        .child(
            card(&props.theme)
                .child(heading("Toast placement"))
                .child(
                    row()
                        .justify_between()
                        .child(div().text_size(px(13.)).child("Corner"))
                        .child(placement),
                )
                .child(delay_field)
                .child(muted(
                    &props.theme,
                    "Notifications are held for this delay and discarded if the agent has moved on. Values outside the range are not applied.",
                )),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delay_limits_are_inclusive() {
        assert_eq!(delay("0"), Some(0));
        assert_eq!(delay(" 3600 "), Some(3600));
        for invalid in ["-1", "3601", "1.5", "", "NaN"] {
            assert_eq!(delay(invalid), None);
        }
    }
}
