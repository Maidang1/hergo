//! Attention and completion reminders. Dismissing never closes a terminal.
use crate::{
    settings::{button, card, column, heading, muted, row},
    state::{ReminderItem, RemindersProps, UiAction, UiCommandSink},
};
use gpui::{AnyElement, App, Window, div, prelude::*, px};
use herdr_workspace::status::ProgramState;

fn reminder_label(item: &ReminderItem) -> &str {
    match item.program_state.as_ref() {
        Some(ProgramState::Blocked) => "Needs attention",
        Some(ProgramState::Done) => "Done",
        Some(state) => state.label(),
        None => "Reminder",
    }
}

pub fn render(
    props: &RemindersProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    if !props.open {
        return div().into_any_element();
    }
    let theme = &props.theme;
    let mut drawer = column()
        .id("reminders-drawer")
        .w(px(344.))
        .max_w_full()
        .h_full()
        .p_4()
        .bg(theme.palette.content.to_rgba())
        .text_color(theme.palette.text)
        .text_size(px(13.))
        .border_l_1()
        .border_color(theme.palette.border)
        .child(
            row()
                .justify_between()
                .child(heading(format!("Reminders · {}", props.items.len())))
                .child(button(
                    "reminders-close",
                    "Close",
                    theme,
                    sink,
                    UiAction::ToggleReminders,
                    true,
                )),
        )
        .child(button(
            "reminders-dismiss-all",
            "Dismiss all",
            theme,
            sink,
            UiAction::DismissAllReminders,
            !props.items.is_empty(),
        ));
    if !props.watchers.is_empty() {
        drawer = drawer.child(
            column()
                .gap_1()
                .child(muted(
                    theme,
                    format!("Active watchers · {}", props.watchers.len()),
                ))
                .children(props.watchers.iter().map(|w| {
                    card(theme).child(
                        row()
                            .justify_between()
                            .child(
                                column()
                                    .flex_1()
                                    .min_w_0()
                                    .child(heading(w.address.clone()))
                                    .child(muted(theme, w.label.clone())),
                            )
                            .child(button(
                                format!("watcher-cancel-{}", w.id),
                                "Cancel",
                                theme,
                                sink,
                                UiAction::CancelWatcher(w.id.clone()),
                                true,
                            )),
                    )
                })),
        );
    }
    if props.items.is_empty() && props.watchers.is_empty() {
        drawer = drawer.child(
            column()
                .flex_1()
                .justify_center()
                .child(heading("All caught up"))
                .child(muted(
                    theme,
                    "Attention and completion reminders will appear here.",
                )),
        );
    } else if !props.items.is_empty() {
        drawer = drawer.child(
            column()
                .id("reminders-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(props.items.iter().map(|item| {
                    let color = match item.program_state {
                        Some(ProgramState::Blocked) => theme.palette.warning,
                        Some(ProgramState::Done) => theme.palette.success,
                        Some(ProgramState::Error) => theme.palette.danger,
                        _ => theme.palette.secondary,
                    };
                    card(theme)
                        .when(item.unread, |el| el.border_color(theme.palette.accent))
                        .child(
                            row()
                                .justify_between()
                                .child(
                                    muted(theme, reminder_label(item).to_owned()).text_color(color),
                                )
                                .when(item.unread, |el| el.child(muted(theme, "Unread"))),
                        )
                        .child(heading(item.title.clone()))
                        .child(muted(theme, item.body.clone()))
                        .child(muted(
                            theme,
                            format!("{} · {}", item.space_id, item.pane_id),
                        ))
                        .child(
                            row()
                                .child(button(
                                    format!("reminder-jump-{}", item.id),
                                    "Jump to terminal",
                                    theme,
                                    sink,
                                    UiAction::JumpToReminder(item.id.clone()),
                                    !item.pane_id.is_empty(),
                                ))
                                .child(button(
                                    format!("reminder-dismiss-{}", item.id),
                                    "Dismiss",
                                    theme,
                                    sink,
                                    UiAction::DismissReminder(item.id.clone()),
                                    true,
                                )),
                        )
                })),
        );
    }
    crate::motion::enter_fade(
        drawer,
        "reminders-drawer-enter",
        crate::motion::DRAWER_ENTER,
    )
    .into_any_element()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_distinguish_attention_and_completion() {
        let mut item = ReminderItem {
            id: "r1".into(),
            pane_id: "t1".into(),
            space_id: "s1".into(),
            title: String::new(),
            body: String::new(),
            program_state: None,
            unread: true,
        };
        assert_eq!(reminder_label(&item), "Reminder");
        item.program_state = Some(ProgramState::Blocked);
        assert_eq!(reminder_label(&item), "Needs attention");
        item.program_state = Some(ProgramState::Done);
        assert_eq!(reminder_label(&item), "Done");
    }
}
