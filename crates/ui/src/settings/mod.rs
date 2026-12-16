//! Settings sections and small controls shared by the owned panel views.
pub mod about;
pub mod appearance;
pub mod core_runtime;
pub mod machines;
pub mod notifications;
pub mod templates;
pub mod terminal;

use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnimationExt as _, AnyElement, App, Div, Entity, FontWeight, SharedString, SpringAnimation,
    Stateful, Subscription, Window, div, prelude::*, px,
};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use herdr_design::Icon;
use herdr_prefs::Settings;

use crate::state::{SettingsProps, SettingsSection, UiAction, UiCommandSink, UiTheme, emit};

pub(crate) fn column() -> Div {
    div().flex().flex_col().gap_3().min_w_0()
}

pub(crate) fn row() -> Div {
    div().flex().items_center().gap_2().min_w_0()
}

pub(crate) fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

pub(crate) fn muted(theme: &UiTheme, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(theme.palette.secondary)
        .child(text.into())
}

pub(crate) fn card(theme: &UiTheme) -> Div {
    let surface = if theme.is_dark {
        theme.palette.shell
    } else {
        theme.palette.elevated
    };
    column()
        .p(px(14.))
        .rounded(px(10.))
        .bg(surface.to_rgba())
        .border_1()
        .border_color(theme.palette.border)
}

pub(crate) fn property(theme: &UiTheme, label: &str, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .py(px(3.))
        .min_w_0()
        .child(muted(theme, label.to_owned()).flex_shrink_0())
        .child(
            div()
                .text_size(px(12.))
                .text_color(theme.palette.text)
                .truncate()
                .min_w_0()
                .child(value.into()),
        )
}

pub(crate) fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    theme: &UiTheme,
    sink: &UiCommandSink,
    action: UiAction,
    enabled: bool,
) -> Stateful<Div> {
    let sink = sink.clone();
    control(id, label, theme, enabled, move |window, cx| {
        emit(&sink, action.clone(), window, cx)
    })
}

pub(crate) fn control(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    theme: &UiTheme,
    enabled: bool,
    activate: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let activate = Rc::new(activate);
    let keys = activate.clone();
    div()
        .id(id.into())
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .when(!enabled, |el| el.aria_description("Unavailable"))
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(theme.palette.border)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if enabled {
            theme.palette.text
        } else {
            theme.palette.disabled
        })
        .bg(theme.palette.inset.to_rgba())
        .when(enabled, |el| {
            el.cursor_pointer()
                .tab_index(0)
                .hover(|s| s.bg(theme.palette.hover.to_rgba()))
                .focus_visible(|s| s.border_color(theme.palette.focus))
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if enabled {
                activate(window, cx);
            }
        })
        .on_key_down(move |event, window, cx| {
            if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                keys(window, cx);
            }
        })
        .child(label)
}

pub(crate) fn segmented_track(theme: &UiTheme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(7.))
        .bg(theme.palette.inset.to_rgba())
        .border_1()
        .border_color(theme.palette.border)
}

pub(crate) fn segmented_item(
    props: &SettingsProps,
    sink: &UiCommandSink,
    id: &str,
    label: &str,
    selected: bool,
    edit: impl FnOnce(&mut Settings),
) -> Stateful<Div> {
    let mut next = props.settings.clone();
    edit(&mut next);
    let p = props.theme.palette;
    let enabled = !props.busy;
    let send = sink.clone();
    let key_send = sink.clone();
    let key_next = next.clone();
    let title: SharedString = label.to_owned().into();
    div()
        .id(id.to_owned())
        .role(gpui::Role::Button)
        .aria_label(title.clone())
        .aria_selected(selected)
        .flex()
        .items_center()
        .justify_center()
        .h(px(24.))
        .px(px(10.))
        .rounded(px(5.))
        .border_1()
        .border_color(if selected {
            gpui::Hsla::from(p.border)
        } else {
            gpui::transparent_black()
        })
        .when(selected, |d| {
            d.bg(gpui::Hsla::from(p.elevated))
                .font_weight(FontWeight::MEDIUM)
        })
        .text_size(px(12.))
        .text_color(if selected { p.text } else { p.secondary })
        .when(enabled, |el| {
            el.cursor_pointer()
                .tab_index(0)
                .when(!selected, |el| {
                    el.hover(move |s| s.bg(gpui::Hsla::from(p.hover)))
                })
                .focus_visible(move |s| s.border_color(p.focus))
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if enabled {
                emit(&send, UiAction::UpdateSettings(next.clone()), window, cx);
            }
        })
        .on_key_down(move |event, window, cx| {
            if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                emit(
                    &key_send,
                    UiAction::UpdateSettings(key_next.clone()),
                    window,
                    cx,
                );
            }
        })
        .child(title)
}

pub(crate) fn toggle(
    props: &SettingsProps,
    sink: &UiCommandSink,
    id: &str,
    label: &str,
    enabled: bool,
    edit: impl FnOnce(&mut Settings),
) -> Div {
    let mut next = props.settings.clone();
    edit(&mut next);
    let p = props.theme.palette;
    let interactive = !props.busy;
    let send = sink.clone();
    let key_send = sink.clone();
    let key_next = next.clone();
    let label_str: SharedString = label.to_owned().into();
    let knob_bg = if enabled {
        herdr_design::Color::hex("#FFFFFF")
    } else if props.theme.is_dark {
        p.secondary
    } else {
        p.elevated
    };
    let track = div()
        .id(id.to_owned())
        .role(gpui::Role::Switch)
        .aria_label(label_str.clone())
        .aria_selected(enabled)
        .flex()
        .items_center()
        .w(px(34.))
        .h(px(20.))
        .flex_shrink_0()
        .rounded_full()
        .p(px(2.))
        .border_1()
        .border_color(if enabled { p.accent } else { p.border })
        .bg(if enabled {
            gpui::Hsla::from(p.accent)
        } else {
            gpui::Hsla::from(p.inset)
        })
        .when(interactive, |el| {
            el.cursor_pointer()
                .tab_index(0)
                .focus_visible(move |s| s.border_color(p.focus))
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if interactive {
                emit(&send, UiAction::UpdateSettings(next.clone()), window, cx);
            }
        })
        .on_key_down(move |event, window, cx| {
            if interactive && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                emit(
                    &key_send,
                    UiAction::UpdateSettings(key_next.clone()),
                    window,
                    cx,
                );
            }
        })
        .child(
            div()
                .size(px(14.))
                .rounded_full()
                .bg(gpui::Hsla::from(knob_bg))
                .with_spring(
                    SharedString::from(format!("toggle-knob-{id}")),
                    SpringAnimation::new(crate::motion::TOGGLE_SPRING).to(if enabled {
                        14.0_f32
                    } else {
                        0.0_f32
                    }),
                    |el, offset| el.ml(px(offset.clamp(0.0, 14.0))),
                ),
        );
    row()
        .justify_between()
        .py(px(2.))
        .child(div().text_size(px(13.)).text_color(p.text).child(label_str))
        .child(track)
}

type Change = Rc<dyn Fn(String, &mut Window, &mut App)>;
type Submit = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Retains the editor, selection and IME state across parent renders. The callback
/// is replaced each frame, so edits never capture an old settings/dialog snapshot.
struct TextField {
    input: Entity<InputState>,
    external: String,
    placeholder: String,
    callbacks: Rc<RefCell<(Change, Option<Submit>)>>,
    _subscription: Subscription,
}

struct TextareaFieldState {
    input: Entity<TextareaState>,
    external: String,
    placeholder: String,
    callback: Rc<RefCell<Change>>,
    _subscription: Subscription,
}

pub(crate) struct Field<'a> {
    pub id: String,
    pub label: &'a str,
    pub value: &'a str,
    pub placeholder: &'a str,
    pub disabled: bool,
    pub autofocus: bool,
}

fn replace_callbacks(cell: &Rc<RefCell<(Change, Option<Submit>)>>, next: (Change, Option<Submit>)) {
    *cell.borrow_mut() = next;
}

fn clone_callbacks(cell: &Rc<RefCell<(Change, Option<Submit>)>>) -> (Change, Option<Submit>) {
    cell.borrow().clone()
}

pub(crate) fn text_field(
    field: Field<'_>,
    window: &mut Window,
    cx: &mut App,
    change: impl Fn(String, &mut Window, &mut App) + 'static,
    submit: Option<Submit>,
) -> AnyElement {
    let next_callbacks: (Change, Option<Submit>) = (Rc::new(change), submit);
    let init_callbacks = next_callbacks.clone();
    let value = field.value.to_owned();
    let placeholder = field.placeholder.to_owned();
    let autofocus = field.autofocus;
    let state = window.use_keyed_state(SharedString::from(field.id.clone()), cx, |window, cx| {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value.clone())
                .placeholder(placeholder.clone())
        });
        if autofocus {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        let callbacks = Rc::new(RefCell::new(init_callbacks));
        let listener = callbacks.clone();
        let subscription = window.subscribe(&input, cx, move |input, event, window, cx| {
            // Clone before invoking callbacks: they may synchronously render the parent.
            let (change, submit) = clone_callbacks(&listener);
            match event {
                InputEvent::Change => change(input.read(cx).value().to_string(), window, cx),
                InputEvent::PressEnter { shift, .. } => {
                    if let Some(submit) = submit {
                        submit(*shift, window, cx);
                    }
                }
                _ => {}
            }
        });
        TextField {
            input,
            external: value,
            placeholder,
            callbacks,
            _subscription: subscription,
        }
    });
    let input = state.update(cx, |state, cx| {
        replace_callbacks(&state.callbacks, next_callbacks);
        if state.placeholder != field.placeholder {
            state.placeholder = field.placeholder.to_owned();
            state.input.update(cx, |input, cx| {
                input.set_placeholder(field.placeholder.to_owned(), window, cx)
            });
        }
        if state.external != field.value {
            state.external = field.value.to_owned();
            if state.input.read(cx).value().as_ref() != field.value {
                state.input.update(cx, |input, cx| {
                    input.set_value(field.value.to_owned(), window, cx)
                });
            }
        }
        state.input.clone()
    });
    column()
        .gap_1()
        .when(!field.label.is_empty(), |el| {
            el.child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(field.label.to_owned()),
            )
        })
        .child(
            Input::new(&input)
                .aria_label(field.label.to_owned())
                .disabled(field.disabled),
        )
        .into_any_element()
}

pub(crate) fn textarea_field(
    field: Field<'_>,
    height: gpui::Pixels,
    window: &mut Window,
    cx: &mut App,
    change: impl Fn(String, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let next_cb: Change = Rc::new(change);
    let init_cb = next_cb.clone();
    let value = field.value.to_owned();
    let placeholder = field.placeholder.to_owned();
    let autofocus = field.autofocus;
    let state = window.use_keyed_state(SharedString::from(field.id.clone()), cx, |window, cx| {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .default_value(value.clone())
                .placeholder(placeholder.clone())
        });
        if autofocus {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        let callback = Rc::new(RefCell::new(init_cb));
        let listener = callback.clone();
        let subscription = window.subscribe(&input, cx, move |input, event, window, cx| {
            let cb = listener.borrow().clone();
            if matches!(event, InputEvent::Change) {
                cb(input.read(cx).value().to_string(), window, cx);
            }
        });
        TextareaFieldState {
            input,
            external: value,
            placeholder,
            callback,
            _subscription: subscription,
        }
    });
    let input = state.update(cx, |state, cx| {
        *state.callback.borrow_mut() = next_cb;
        if state.placeholder != field.placeholder {
            state.placeholder = field.placeholder.to_owned();
            state.input.update(cx, |input, cx| {
                input.set_placeholder(field.placeholder.to_owned(), window, cx)
            });
        }
        if state.external != field.value {
            state.external = field.value.to_owned();
            if state.input.read(cx).value().as_ref() != field.value {
                state.input.update(cx, |input, cx| {
                    input.set_value(field.value.to_owned(), window, cx)
                });
            }
        }
        state.input.clone()
    });
    column()
        .gap_1()
        .when(!field.label.is_empty(), |el| {
            el.child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(field.label.to_owned()),
            )
        })
        .child(
            Textarea::new(&input)
                .h(height)
                .aria_label(field.label.to_owned())
                .disabled(field.disabled),
        )
        .into_any_element()
}

struct ModalFocus {
    focus: gpui::FocusHandle,
    previous: Option<gpui::FocusHandle>,
}

/// Restore terminal/settings focus when an overlay is removed, without stealing
/// focus from a newly opened overlay.
pub(crate) fn modal_focus(
    id: impl Into<gpui::ElementId>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::FocusHandle {
    window
        .use_keyed_state(id, cx, |window, cx| {
            let previous = window.focused(cx);
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            cx.on_release_in(window, |state: &mut ModalFocus, window, cx| {
                if (window.focused(cx).is_none() || state.focus.contains_focused(window, cx))
                    && let Some(previous) = &state.previous
                {
                    window.focus(previous, cx);
                }
            })
            .detach();
            ModalFocus { focus, previous }
        })
        .read(cx)
        .focus
        .clone()
}

/// Keeps Tab navigation within an overlay even when the workspace has other
/// focusable controls. The modal itself is the boundary tab stop.
pub(crate) fn modal_tab(
    focus: &gpui::FocusHandle,
    backwards: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if backwards {
        window.focus_prev(cx);
    } else {
        window.focus_next(cx);
    }
    if !focus.contains_focused(window, cx) {
        window.focus(focus, cx);
        if !backwards {
            window.focus_next(cx);
        }
    }
}

/// Input keybindings dispatch before raw key handlers. Capture navigation at
/// the action layer as well, so Tab never inserts a tab into a modal field.
pub(crate) fn modal_navigation(
    element: Stateful<Div>,
    focus: &gpui::FocusHandle,
    close: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let next = focus.clone();
    let previous = focus.clone();
    element
        .capture_action(move |_: &gpui_component::input::IndentInline, window, cx| {
            cx.stop_propagation();
            modal_tab(&next, false, window, cx);
        })
        .capture_action(
            move |_: &gpui_component::input::OutdentInline, window, cx| {
                cx.stop_propagation();
                modal_tab(&previous, true, window, cx);
            },
        )
        .capture_action(move |_: &gpui_component::input::Escape, window, cx| {
            cx.stop_propagation();
            close(window, cx);
        })
}

const fn section_icon(section: SettingsSection) -> Icon {
    match section {
        SettingsSection::Appearance => Icon::Palette,
        SettingsSection::Terminal => Icon::Terminal,
        SettingsSection::Notifications => Icon::Bell,
        SettingsSection::CoreRuntime => Icon::Server,
        SettingsSection::Templates => Icon::PanelsTopLeft,
        SettingsSection::Machines => Icon::Network,
        SettingsSection::About => Icon::SquareCode,
    }
}

const fn section_description(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::Appearance => "Colors and window appearance.",
        SettingsSection::Terminal => "Typography, cursor, and terminal behavior.",
        SettingsSection::Notifications => "Reminders, toast cards, and system notifications.",
        SettingsSection::CoreRuntime => "Connection, session, and hc configuration.",
        SettingsSection::Templates => "Launch and manage workspace templates.",
        SettingsSection::Machines => "SSH hosts, remote cores, and Iroh network devices.",
        SettingsSection::About => "App version, updates, and shortcuts.",
    }
}

pub fn render(
    props: &SettingsProps,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    if !props.open {
        return div().into_any_element();
    }
    let focus = modal_focus("settings-focus", window, cx);
    let theme = &props.theme;
    let p = theme.palette;
    let content = match props.section {
        SettingsSection::Appearance => appearance::render(props, sink, window, cx),
        SettingsSection::Terminal => terminal::render(props, sink, window, cx),
        SettingsSection::Notifications => notifications::render(props, sink, window, cx),
        SettingsSection::CoreRuntime => core_runtime::render(props, sink, window, cx),
        SettingsSection::Templates => templates::render(props, sink, window, cx),
        SettingsSection::Machines => machines::render(props, sink, window, cx),
        SettingsSection::About => about::render(props, sink, window, cx),
    };
    let navigation = SettingsSection::ALL.into_iter().map(|section| {
        let active = section == props.section;
        let nav_sink = sink.clone();
        let key_sink = sink.clone();
        let fill = if active {
            p.accent.alpha(if theme.is_dark { 0.20 } else { 0.12 })
        } else if theme.window_active {
            p.row_selected
        } else {
            p.selected
        };
        let icon_color = if active { p.accent } else { p.secondary };
        div()
            .id(format!("settings-section-{section:?}"))
            .role(gpui::Role::Button)
            .aria_label(section.label())
            .aria_selected(active)
            .flex()
            .items_center()
            .gap(px(10.))
            .w_full()
            .h(px(32.))
            .px(px(10.))
            .rounded(px(8.))
            .cursor_pointer()
            .tab_index(0)
            .when(active, |d| {
                d.bg(gpui::Hsla::from(fill)).font_weight(FontWeight::MEDIUM)
            })
            .hover(move |d| d.bg(gpui::Hsla::from(if active { fill } else { p.hover })))
            .focus_visible(move |d| d.border_1().border_color(p.focus))
            .text_size(px(13.))
            .text_color(if active { p.text } else { p.secondary })
            .child(section_icon(section).svg(icon_color).size(px(15.)))
            .child(div().flex_1().truncate().child(section.label()))
            .when(
                section == SettingsSection::About && props.app_update.available_version().is_some(),
                |el| {
                    el.child(
                        div()
                            .size(px(6.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(gpui::Hsla::from(p.accent)),
                    )
                },
            )
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                emit(
                    &nav_sink,
                    UiAction::SelectSettingsSection(section),
                    window,
                    cx,
                );
            })
            .on_key_down(move |event, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    emit(
                        &key_sink,
                        UiAction::SelectSettingsSection(section),
                        window,
                        cx,
                    );
                }
            })
    });

    let close = sink.clone();
    let keyboard = sink.clone();
    let keys_focus = focus.clone();
    let action_close = sink.clone();
    let reset_sink = sink.clone();
    let close_btn_sink = sink.clone();
    let can_reset = !props.busy;

    let sidebar_rail = div()
        .flex()
        .flex_col()
        .w(px(228.))
        .h_full()
        .flex_shrink_0()
        .bg(p.shell.to_hsla())
        .border_r_1()
        .border_color(p.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(68.))
                .px(px(16.))
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(26.))
                        .flex_shrink_0()
                        .rounded(px(7.))
                        .bg(p.accent.alpha(0.15).to_rgba())
                        .child(Icon::Settings.svg(p.accent).size(px(15.))),
                )
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child("Settings"),
                ),
        )
        .child(
            div()
                .id("settings-nav-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(12.))
                .py(px(6.))
                .gap(px(3.))
                .children(navigation),
        )
        .child(
            div()
                .flex()
                .items_center()
                .h(px(52.))
                .px(px(12.))
                .flex_shrink_0()
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .id("settings-reset")
                        .role(gpui::Role::Button)
                        .aria_label("Reset defaults")
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .w_full()
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(8.))
                        .text_size(px(12.))
                        .text_color(if can_reset { p.secondary } else { p.disabled })
                        .when(can_reset, |d| {
                            d.cursor_pointer()
                                .tab_index(0)
                                .hover(move |s| s.bg(gpui::Hsla::from(p.hover)))
                                .focus_visible(move |s| s.border_1().border_color(p.focus))
                        })
                        .child(
                            Icon::RotateCw
                                .svg(if can_reset { p.secondary } else { p.disabled })
                                .size(px(13.)),
                        )
                        .child("Reset defaults")
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            if can_reset {
                                emit(&reset_sink, UiAction::ResetSettingsDefaults, window, cx);
                            }
                        }),
                ),
        );

    let content_pane = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(p.grouped.to_hsla())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .h(px(72.))
                .px(px(24.))
                .flex_shrink_0()
                .border_b_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(17.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(props.section.label()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.secondary)
                                .truncate()
                                .child(section_description(props.section)),
                        ),
                )
                .child(crate::chrome::icon_button(
                    "settings-close",
                    Icon::X,
                    "Close · Esc",
                    false,
                    UiAction::CloseSettings,
                    theme,
                    &close_btn_sink,
                )),
        )
        .child(
            div()
                .id("settings-content")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(24.))
                .py(px(20.))
                .gap(px(18.))
                .child(content),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(40.))
                .px(px(24.))
                .flex_shrink_0()
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.tertiary)
                        .child("Preferences apply immediately."),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.secondary)
                        .when(props.busy, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(crate::motion::spinner(p.secondary, px(12.)))
                                    .child("Applying changes…"),
                            )
                        })
                        .when_some(
                            (!props.busy)
                                .then(|| props.status_message.clone())
                                .flatten(),
                            |el, message| el.child(message),
                        ),
                ),
        );

    div()
        .id("settings-overlay")
        .absolute()
        .inset_0()
        .p_6()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::rgba(0x00000078))
        .occlude()
        .on_click(move |_, window, cx| emit(&close, UiAction::CloseSettings, window, cx))
        .child(crate::motion::enter_slide_y(
            div()
                .id("settings-modal")
                .role(gpui::Role::Dialog)
                .aria_label("Settings")
                .track_focus(&focus)
                .tab_group()
                .map(|el| {
                    modal_navigation(el, &focus, move |window, cx| {
                        emit(&action_close, UiAction::CloseSettings, window, cx);
                    })
                })
                .flex()
                .flex_row()
                .w(px(980.))
                .max_w_full()
                .h(px(680.))
                .max_h_full()
                .overflow_hidden()
                .bg(p.grouped.to_hsla())
                .text_color(p.text)
                .text_size(px(13.))
                .rounded(px(14.))
                .border_1()
                .border_color(p.border)
                .shadow(vec![
                    gpui::BoxShadow {
                        color: p.content_shadow.alpha(0.45).to_hsla(),
                        offset: gpui::point(px(0.), px(2.)),
                        blur_radius: px(8.),
                        spread_radius: px(0.),
                        inset: false,
                    },
                    gpui::BoxShadow {
                        color: gpui::rgba(0x00000055).into(),
                        offset: gpui::point(px(0.), px(16.)),
                        blur_radius: px(36.),
                        spread_radius: px(-4.),
                        inset: false,
                    },
                ])
                .on_click(|_, _, cx| cx.stop_propagation())
                .capture_key_down(move |event, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        emit(&keyboard, UiAction::CloseSettings, window, cx);
                    } else if event.keystroke.key == "tab" {
                        cx.stop_propagation();
                        modal_tab(&keys_focus, event.keystroke.modifiers.shift, window, cx);
                    }
                })
                .child(sidebar_rail)
                .child(content_pane),
            "settings-modal-enter",
            crate::motion::OVERLAY_ENTER,
            8.0,
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_field_callbacks_replace_without_double_borrow() {
        let first: (Change, Option<Submit>) = (Rc::new(|_, _, _| {}), None);
        let cell = Rc::new(RefCell::new(first.clone()));
        replace_callbacks(&cell, first);
        let (change, submit) = clone_callbacks(&cell);
        assert!(submit.is_none());
        let second: (Change, Option<Submit>) = (change, Some(Rc::new(|_, _, _| {})));
        replace_callbacks(&cell, second);
        let (_, submit_after) = clone_callbacks(&cell);
        assert!(submit_after.is_some());
    }
}
