//! Original Hergo terminal content grid: single panes sit edge-to-edge without card borders
//! or headers; split views use flush 1px hairlines and compact 32px headers.
use crate::{
    chrome::icon_button,
    sidebar::ResizePreview,
    state::{DialogKind, PaneGridProps, PaneViewCard, UiAction, UiCommandSink, UiTheme, emit},
};
use gpui::{
    AnyElement, App, Bounds, CursorStyle, Focusable, FontWeight, MouseButton, Pixels, Point,
    Window, canvas, div, prelude::*, px, relative,
};
use herdr_design::{Icon, agent_mark};
use herdr_workspace::{
    geometry::{Direction, Rect, SplitDirection, SplitRect, clamp_ratio},
    tree::TreePath,
};
use std::{cell::Cell, rc::Rc};

fn source_area(props: &PaneGridProps) -> Option<Rect> {
    let mut rects = props
        .panes
        .iter()
        .map(|p| p.rect.rect)
        .chain(props.splits.iter().map(|s| s.rect))
        .filter(Rect::is_valid);
    let first = rects.next()?;
    let (mut left, mut top, mut right, mut bottom) =
        (first.x, first.y, first.right(), first.bottom());
    for r in rects {
        left = left.min(r.x);
        top = top.min(r.y);
        right = right.max(r.right());
        bottom = bottom.max(r.bottom());
    }
    let area = Rect::new(left, top, right - left, bottom - top);
    area.is_valid().then_some(area)
}

fn relative_rect(rect: Rect, area: Rect) -> Option<Rect> {
    if !area.is_valid() || !area.contains(rect) {
        return None;
    }
    Some(Rect::new(
        (rect.x - area.x) / area.width,
        (rect.y - area.y) / area.height,
        rect.width / area.width,
        rect.height / area.height,
    ))
}

fn dragged_ratio(initial: f64, delta: f64, span: f64) -> Option<f64> {
    if !initial.is_finite() || !delta.is_finite() || !span.is_finite() || span <= 0. {
        return None;
    }
    Some(clamp_ratio(initial + delta / span))
}

fn cwd_basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return if path.is_empty() { "" } else { "/" };
    }
    trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed)
}

#[derive(Clone)]
struct SplitDrag {
    space_id: Option<String>,
    path: TreePath,
    ratio: f64,
    direction: SplitDirection,
    start: Rc<Cell<Point<Pixels>>>,
    span: Rc<Cell<f64>>,
}

fn pill_action(
    id: impl Into<gpui::ElementId>,
    label: impl Into<String>,
    tint: gpui::Rgba,
    action: UiAction,
    theme: &UiTheme,
    sink: &UiCommandSink,
) -> AnyElement {
    let p = theme.palette;
    let sink = sink.clone();
    div()
        .id(id)
        .px(px(7.))
        .py(px(2.))
        .rounded_full()
        .bg(gpui::Hsla::from(p.elevated))
        .border_1()
        .border_color(tint.alpha(0.35))
        .text_size(px(10.5))
        .text_color(tint)
        .cursor_pointer()
        .hover(move |d| d.bg(gpui::Hsla::from(p.hover)))
        .child(label.into())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            emit(&sink, action.clone(), window, cx);
        })
        .into_any_element()
}

fn pane_status_pills(
    card: &PaneViewCard,
    theme: &UiTheme,
    sink: &UiCommandSink,
) -> Vec<AnyElement> {
    let p = theme.palette;
    let mut pills = Vec::new();
    if card.observing {
        pills.push(pill_action(
            format!("pane-{}-observing", card.pane_id),
            "Observing",
            p.warning.into(),
            UiAction::ToggleObservePane(card.pane_id.clone()),
            theme,
            sink,
        ));
    } else if !card.leads_size && card.is_live {
        pills.push(pill_action(
            format!("pane-{}-following", card.pane_id),
            format!("Following {}×{}", card.grid_cols, card.grid_rows),
            p.secondary.into(),
            UiAction::ClaimSizeControl(card.pane_id.clone()),
            theme,
            sink,
        ));
    }
    if let Some(pct) = card.progress {
        let clamped = pct.min(100);
        pills.push(
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .px(px(7.))
                .py(px(2.))
                .rounded_full()
                .bg(gpui::Hsla::from(p.elevated))
                .border_1()
                .border_color(p.border)
                .child(
                    div()
                        .w(px(28.))
                        .h(px(3.))
                        .rounded_full()
                        .bg(gpui::Hsla::from(p.border))
                        .child(
                            div()
                                .h_full()
                                .w(relative(f32::from(clamped) / 100.0))
                                .rounded_full()
                                .bg(gpui::Hsla::from(p.accent)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(p.secondary)
                        .child(format!("{clamped}%")),
                )
                .into_any_element(),
        );
    }
    pills
}

fn first_message_banner(
    card: &PaneViewCard,
    err: &str,
    theme: &UiTheme,
    sink: &UiCommandSink,
) -> AnyElement {
    let p = theme.palette;
    div()
        .id(format!("pane-{}-first-msg-warn", card.pane_id))
        .flex()
        .items_center()
        .gap(px(8.))
        .w_full()
        .px(px(10.))
        .py(px(6.))
        .bg(gpui::Hsla::from(p.warning.alpha(0.12)))
        .border_b_1()
        .border_color(p.warning.alpha(0.35))
        .child(Icon::TriangleAlert.svg(p.warning).size(px(14.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.5))
                .text_color(p.text)
                .child(format!("Initial prompt not delivered: {err}")),
        )
        .child(pill_action(
            format!("pane-{}-send-keys", card.pane_id),
            "Send keys…",
            p.text.into(),
            UiAction::OpenDialog(DialogKind::SendToTerminal {
                address: card.pane_id.clone(),
                is_blocked: matches!(
                    card.program_state,
                    Some(herdr_workspace::status::ProgramState::Blocked)
                ),
                default_keys: true,
            }),
            theme,
            sink,
        ))
        .child(pill_action(
            format!("pane-{}-copy-first-err", card.pane_id),
            "Copy error",
            p.secondary.into(),
            UiAction::CopyText(err.to_owned()),
            theme,
            sink,
        ))
        .into_any_element()
}

fn pane_body(
    card: &PaneViewCard,
    single_pane: bool,
    props: &PaneGridProps,
    sink: &UiCommandSink,
) -> AnyElement {
    let p = props.theme.palette;
    let pane_id = card.pane_id.clone();
    let body_sink = sink.clone();
    let mut body = div()
        .id(format!("pane-body-{pane_id}"))
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .overflow_hidden()
        .bg(gpui::Hsla::from(p.content))
        .px(px(if single_pane { 12. } else { 8. }))
        .py(px(if single_pane { 8. } else { 6. }))
        .capture_any_mouse_down(move |event, window, cx| {
            if event.button == MouseButton::Left {
                emit(&body_sink, UiAction::FocusPane(pane_id.clone()), window, cx);
            }
        });
    if let Some(terminal) = &card.terminal {
        body = body.child(terminal.clone());
    } else if let Some(reason) = &card.recovering_reason {
        body = body.child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(p.secondary)
                .child(crate::motion::spinner(p.secondary, px(18.)))
                .child("Recovering kept terminal…")
                .child(
                    div()
                        .max_w(px(420.))
                        .text_size(px(11.))
                        .text_color(p.tertiary)
                        .child(reason.clone()),
                ),
        );
    } else if !card.is_live {
        let output = card.finished_output.clone().unwrap_or_default();
        let has_output = !output.trim().is_empty();
        let summary = card
            .exit_summary
            .clone()
            .unwrap_or_else(|| "Terminal has exited".to_owned());
        body = body.child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .p(px(12.))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text)
                        .child(summary),
                )
                .when(has_output, |d| {
                    d.child(
                        div()
                            .id(format!("pane-{}-exit-tail", card.pane_id))
                            .w_full()
                            .max_w(px(720.))
                            .max_h(px(260.))
                            .overflow_y_scroll()
                            .p(px(10.))
                            .rounded(px(6.))
                            .bg(gpui::Hsla::from(p.shell))
                            .border_1()
                            .border_color(p.border)
                            .font_family("monospace")
                            .text_size(px(11.5))
                            .text_color(p.secondary)
                            .child(output.clone()),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .when(has_output, |d| {
                            d.child(pill_action(
                                format!("pane-{}-copy-out", card.pane_id),
                                "Copy output",
                                p.text.into(),
                                UiAction::CopyText(output.clone()),
                                &props.theme,
                                sink,
                            ))
                        })
                        .child(pill_action(
                            format!("pane-{}-read-full", card.pane_id),
                            "View full",
                            p.secondary.into(),
                            UiAction::ReadTerminalOutput {
                                address: card.pane_id.clone(),
                                lines: 5000,
                            },
                            &props.theme,
                            sink,
                        ))
                        .child(icon_button(
                            format!("pane-{}-restart", card.pane_id),
                            Icon::RotateCw,
                            "Restart terminal",
                            false,
                            UiAction::RestartPane(card.pane_id.clone()),
                            &props.theme,
                            sink,
                        ))
                        .child(icon_button(
                            format!("pane-{}-remove", card.pane_id),
                            Icon::Trash2,
                            "Remove terminal",
                            false,
                            UiAction::RemoveTerminal(card.pane_id.clone()),
                            &props.theme,
                            sink,
                        )),
                ),
        );
    } else {
        body = body.child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(p.secondary)
                .child(crate::motion::spinner(p.secondary, px(18.)))
                .child("Attaching terminal…"),
        );
    }
    body.into_any_element()
}

fn pane_card(
    card: &PaneViewCard,
    rect: Rect,
    single_pane: bool,
    props: &PaneGridProps,
    sink: &UiCommandSink,
    _cx: &App,
) -> AnyElement {
    let _ = cwd_basename(&card.cwd);
    let pills = pane_status_pills(card, &props.theme, sink);
    if single_pane {
        let mut root = div()
            .id(format!("pane-single-{}", card.pane_id))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .min_w_0()
            .min_h_0();
        if let Some(err) = card.first_message_error.as_deref() {
            root = root.child(first_message_banner(card, err, &props.theme, sink));
        }
        root = root.child(pane_body(card, true, props, sink));
        if !pills.is_empty() {
            root = root.child(
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .children(pills),
            );
        }
        return root.into_any_element();
    }

    let p = props.theme.palette;
    let pane_id = &card.pane_id;
    let click_id = pane_id.clone();
    let menu_id = pane_id.clone();
    let click_sink = sink.clone();
    let menu_sink = sink.clone();
    let terminal = card.terminal.clone();
    let caption = card.agent_name.clone().unwrap_or_default();
    let caption_color = if card.is_focused { p.text } else { p.secondary };

    let mut header = div()
        .id(format!("pane-header-{pane_id}"))
        .relative()
        .flex()
        .items_center()
        .gap(px(4.))
        .h(px(30.))
        .w_full()
        .flex_shrink_0()
        .px(px(8.))
        .bg(gpui::Hsla::from(p.shell.alpha(0.45)))
        .border_b_1()
        .border_color(p.border)
        .when(card.is_focused, |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .bg(gpui::Hsla::from(p.accent)),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .when(card.is_focused, |d| d.font_weight(FontWeight::MEDIUM))
                .text_color(caption_color)
                .when_some(
                    agent_mark(card.agent_name.as_deref().unwrap_or("")),
                    |d, mark| {
                        d.child(mark.into_element(props.theme.is_dark, px(14.), caption_color))
                    },
                )
                .when(!caption.is_empty(), |d| {
                    d.child(div().truncate().child(caption))
                }),
        )
        .on_click(move |event, window, cx| {
            emit(
                &click_sink,
                UiAction::FocusPane(click_id.clone()),
                window,
                cx,
            );
            if let Some(terminal) = &terminal {
                terminal.read(cx).focus_handle(cx).focus(window, cx);
            }
            if event.click_count() == 2 {
                emit(
                    &click_sink,
                    UiAction::ToggleZoom(Some(click_id.clone())),
                    window,
                    cx,
                );
            }
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            emit(
                &menu_sink,
                UiAction::OpenPaneContextMenu {
                    pane_id: menu_id.clone(),
                    x: event.position.x.into(),
                    y: event.position.y.into(),
                },
                window,
                cx,
            );
        });

    for pill in pills {
        header = header.child(pill);
    }

    let controls = [
        (
            "split-right",
            Icon::Columns2,
            "Split right",
            UiAction::SplitPane {
                pane_id: pane_id.clone(),
                direction: Direction::Right.split_axis(),
            },
        ),
        (
            "split-down",
            Icon::PanelBottom,
            "Split down",
            UiAction::SplitPane {
                pane_id: pane_id.clone(),
                direction: Direction::Down.split_axis(),
            },
        ),
        (
            "zoom",
            Icon::Maximize,
            if card.is_zoomed {
                "Restore panes"
            } else {
                "Zoom pane"
            },
            UiAction::ToggleZoom(Some(pane_id.clone())),
        ),
        (
            "close",
            Icon::X,
            "Close pane",
            UiAction::ClosePane(pane_id.clone()),
        ),
    ];
    for (key, icon, label, action) in controls {
        header = header.child(
            icon_button(
                format!("pane-{pane_id}-{key}"),
                icon,
                label,
                key == "zoom" && card.is_zoomed,
                action,
                &props.theme,
                sink,
            )
            .size(px(24.)),
        );
    }

    let mut inner = div()
        .relative()
        .flex()
        .flex_col()
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .bg(gpui::Hsla::from(p.content))
        .text_color(p.text)
        .child(header)
        .when_some(card.first_message_error.as_deref(), |d, err| {
            d.child(first_message_banner(card, err, &props.theme, sink))
        })
        .child(pane_body(card, false, props, sink));

    if !card.is_focused {
        // Subtle non-blocking dim overlay for unfocused panes matching Original Hergo.
        inner = inner.child(
            div()
                .absolute()
                .left_0()
                .top(px(30.))
                .right_0()
                .bottom_0()
                .bg(gpui::Hsla::from(p.shell.alpha(0.18))),
        );
    }

    div()
        .id(format!("pane-card-{pane_id}"))
        .absolute()
        .left(relative(rect.x as f32))
        .top(relative(rect.y as f32))
        .w(relative(rect.width as f32))
        .h(relative(rect.height as f32))
        .child(inner)
        .into_any_element()
}

fn divider(
    split: &SplitRect,
    area: Rect,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    props: &PaneGridProps,
    sink: &UiCommandSink,
) -> Option<AnyElement> {
    let path = TreePath::from_split_id(&split.id)?;
    if !split.is_valid() {
        return None;
    }
    let rect = relative_rect(split.rect, area)?;
    let p = props.theme.palette;
    let start = Rc::new(Cell::new(Point::default()));
    let span = Rc::new(Cell::new(0.));
    let drag = SplitDrag {
        space_id: props.space_id.clone(),
        path: path.clone(),
        ratio: split.ratio,
        direction: split.direction,
        start,
        span,
    };
    let direction = split.direction;
    let ratio = split.ratio;
    let vertical = direction == SplitDirection::Right;
    let sink = sink.clone();
    let space_id = props.space_id.clone();
    let handle = div()
        .id(format!("pane-divider-{}", split.id))
        .absolute()
        .cursor(if vertical {
            CursorStyle::ResizeLeftRight
        } else {
            CursorStyle::ResizeUpDown
        })
        .when(vertical, |d| {
            d.left(relative((rect.x + rect.width * ratio) as f32))
                .ml(px(-4.))
                .top(relative(rect.y as f32))
                .w(px(8.))
                .h(relative(rect.height as f32))
        })
        .when(!vertical, |d| {
            d.top(relative((rect.y + rect.height * ratio) as f32))
                .mt(px(-4.))
                .left(relative(rect.x as f32))
                .h(px(8.))
                .w(relative(rect.width as f32))
        })
        .hover(move |d| d.bg(gpui::Hsla::from(p.accent.alpha(0.45))))
        .child(
            div()
                .absolute()
                .bg(gpui::Hsla::from(if props.resize_mode {
                    p.warning
                } else {
                    p.border
                }))
                .when(vertical, |d| d.left(px(3.5)).w(px(1.)).h_full())
                .when(!vertical, |d| d.top(px(3.5)).h(px(1.)).w_full()),
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_drag(drag, move |drag, _, window, cx| {
            drag.start.set(window.mouse_position());
            let viewport = bounds.get();
            drag.span.set(if vertical {
                f64::from(f32::from(viewport.size.width)) * rect.width
            } else {
                f64::from(f32::from(viewport.size.height)) * rect.height
            });
            cx.new(|_| ResizePreview)
        })
        .on_drag_move::<SplitDrag>(move |event, window, cx| {
            let drag = event.drag(cx);
            if drag.path != path || drag.space_id != space_id {
                return;
            }
            let delta = event.event.position - drag.start.get();
            let delta = if drag.direction == SplitDirection::Right {
                delta.x
            } else {
                delta.y
            };
            if let Some(ratio) =
                dragged_ratio(drag.ratio, f64::from(f32::from(delta)), drag.span.get())
            {
                emit(
                    &sink,
                    UiAction::SetSplitRatio {
                        path: path.clone(),
                        ratio,
                    },
                    window,
                    cx,
                );
            }
        });
    Some(handle.into_any_element())
}

pub fn render(
    props: &PaneGridProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = props.theme.palette;
    let mut grid = div()
        .id("pane-grid")
        .relative()
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .bg(gpui::Hsla::from(p.content));
    let zoomed = props
        .is_zoomed
        .then(|| {
            props
                .panes
                .iter()
                .find(|p| p.is_zoomed)
                .or_else(|| props.panes.iter().find(|p| p.is_focused))
                .or_else(|| props.panes.first())
        })
        .flatten();
    if let Some(card) = zoomed {
        grid = grid.child(pane_card(
            card,
            Rect::from_size(1., 1.),
            true,
            props,
            sink,
            cx,
        ));
    } else if props.panes.len() == 1 {
        grid = grid.child(pane_card(
            &props.panes[0],
            Rect::from_size(1., 1.),
            true,
            props,
            sink,
            cx,
        ));
    } else if let Some(area) =
        source_area(props).filter(|_| props.panes.iter().any(|p| p.rect.rect.is_valid()))
    {
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let measured = bounds.clone();
        grid = grid.child(
            canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {})
                .absolute()
                .size_full(),
        );
        for card in &props.panes {
            if let Some(rect) = relative_rect(card.rect.rect, area) {
                grid = grid.child(pane_card(card, rect, false, props, sink, cx));
            }
        }
        for split in &props.splits {
            if let Some(handle) = divider(split, area, bounds.clone(), props, sink) {
                grid = grid.child(handle);
            }
        }
    } else {
        grid = grid.child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .text_size(px(13.))
                .text_color(p.secondary)
                .child(if props.connecting {
                    crate::motion::spinner(p.secondary, px(24.)).into_any_element()
                } else {
                    Icon::Terminal
                        .svg(p.tertiary)
                        .size(px(28.))
                        .into_any_element()
                })
                .child(props.empty_message.clone().unwrap_or_else(|| {
                    if props.space_id.is_some() {
                        "No terminals in this workspace".into()
                    } else {
                        "No workspaces yet".into()
                    }
                }))
                .child(icon_button(
                    "pane-empty-new",
                    Icon::Plus,
                    if props.space_id.is_some() {
                        "New terminal"
                    } else {
                        "New workspace"
                    },
                    false,
                    if props.space_id.is_some() {
                        UiAction::NewTabInSpace
                    } else {
                        UiAction::CreateWorkspaceOnMachine(None)
                    },
                    &props.theme,
                    sink,
                )),
        );
    }
    if props.resize_mode {
        grid = grid.child(
            div()
                .absolute()
                .bottom(px(10.))
                .left(px(10.))
                .px(px(10.))
                .py(px(4.))
                .rounded_full()
                .bg(gpui::Hsla::from(p.elevated))
                .text_size(px(11.))
                .text_color(p.warning)
                .child("Resize mode · drag dividers or use arrows · Esc to finish"),
        );
    }
    grid.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_offsets_and_nested_splits_scale_to_container() {
        let area = Rect::new(100., 200., 800., 600.);
        assert_eq!(
            relative_rect(Rect::new(500., 200., 400., 300.), area),
            Some(Rect::new(0.5, 0., 0.5, 0.5))
        );
        assert_eq!(relative_rect(Rect::new(90., 200., 400., 300.), area), None);
        assert_eq!(relative_rect(Rect::new(f64::NAN, 0., 1., 1.), area), None);
        assert_eq!(relative_rect(area, Rect::from_size(0., 0.)), None);
    }
    #[test]
    fn dragging_uses_nested_span_and_stays_bounded() {
        assert_eq!(dragged_ratio(0.5, 50., 200.), Some(0.75));
        assert_eq!(
            dragged_ratio(0.5, -500., 200.),
            Some(herdr_workspace::geometry::MIN_RATIO)
        );
        assert_eq!(
            dragged_ratio(0.5, 500., 200.),
            Some(herdr_workspace::geometry::MAX_RATIO)
        );
        assert_eq!(dragged_ratio(0.5, 10., 0.), None);
        assert_eq!(dragged_ratio(0.5, f64::NAN, 200.), None);
        assert!(TreePath::from_split_id("root").unwrap().is_root());
        assert_eq!(TreePath::from_split_id("01").unwrap().key(), "01");
        assert!(TreePath::from_split_id("invalid").is_none());
    }
    #[test]
    fn cwd_labels_handle_remote_and_windows_paths() {
        assert_eq!(cwd_basename("/home/me/repo/"), "repo");
        assert_eq!(cwd_basename("C:\\work\\repo\\"), "repo");
        assert_eq!(cwd_basename("/"), "/");
        assert_eq!(cwd_basename(""), "");
    }
}
