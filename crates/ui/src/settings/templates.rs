use super::{button, card, column, heading, muted, row};
use crate::state::{DialogKind, SettingsProps, UiAction, UiCommandSink};
use gpui::{AnyElement, App, Window, prelude::*};

fn launchable(name: &str, error: Option<&str>) -> bool {
    !name.trim().is_empty() && error.is_none_or(str::is_empty)
}

pub fn render(
    props: &SettingsProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let theme = &props.theme;
    let mut catalog = column().child(
        row()
            .justify_between()
            .child(heading("hc templates"))
            .child(
                row()
                    .child(button(
                        "templates-new",
                        "+ New template…",
                        theme,
                        sink,
                        UiAction::OpenEditHcTemplate(None),
                        !props.busy,
                    ))
                    .child(button(
                        "templates-refresh",
                        "Refresh",
                        theme,
                        sink,
                        UiAction::RefreshTemplates,
                        !props.busy,
                    )),
            ),
    );
    if props.templates.is_empty() {
        if props.busy {
            catalog = catalog.child(crate::motion::loading_row(
                theme.palette.secondary,
                theme.palette.secondary,
                "Loading templates…",
            ));
        } else {
            catalog = catalog.child(muted(theme, "No hc templates are available."));
        }
    }
    for (index, template) in props.templates.iter().enumerate() {
        let enabled = !props.busy && launchable(&template.name, template.error.as_deref());
        catalog = catalog.child(
            card(theme)
                .child(heading(template.name.clone()))
                .child(muted(theme, template.description.clone()))
                .child(muted(theme, template.command.clone()))
                .when_some(template.error.clone(), |el, error| {
                    el.child(muted(theme, error).text_color(theme.palette.danger))
                })
                .child(
                    row()
                        .flex_wrap()
                        .child(button(
                            format!("template-launch-{index}"),
                            "Launch in workspace",
                            theme,
                            sink,
                            UiAction::LaunchTemplate {
                                name: template.name.clone(),
                                new_space: false,
                            },
                            enabled,
                        ))
                        .child(button(
                            format!("template-task-{index}"),
                            "Launch with task…",
                            theme,
                            sink,
                            UiAction::OpenDialog(DialogKind::SpawnAgent {
                                parent: None,
                                template: Some(template.name.clone()),
                                machine: None,
                                cwd: String::new(),
                            }),
                            enabled,
                        ))
                        .child(button(
                            format!("template-space-{index}"),
                            "New workspace",
                            theme,
                            sink,
                            UiAction::LaunchTemplate {
                                name: template.name.clone(),
                                new_space: true,
                            },
                            enabled,
                        ))
                        .child(button(
                            format!("template-edit-{index}"),
                            "Edit…",
                            theme,
                            sink,
                            UiAction::OpenEditHcTemplate(Some(template.name.clone())),
                            !props.busy,
                        ))
                        .child(button(
                            format!("template-delete-{index}"),
                            "Delete",
                            theme,
                            sink,
                            UiAction::DeleteHcTemplate(template.name.clone()),
                            !props.busy,
                        )),
                ),
        );
    }
    let mut layouts = column().child(
        row()
            .justify_between()
            .child(heading("Saved layouts"))
            .child(button(
                "layout-save",
                "Save current layout…",
                theme,
                sink,
                UiAction::OpenDialog(DialogKind::SaveLayoutTemplate {
                    suggested_name: String::new(),
                }),
                !props.busy,
            )),
    );
    if props.layout_templates.is_empty() {
        layouts = layouts.child(muted(
            theme,
            "No saved layouts. Save a workspace’s split layout to reuse it.",
        ));
    }
    for (index, layout) in props.layout_templates.iter().enumerate() {
        layouts = layouts.child(
            card(theme).child(heading(layout.name.clone())).child(
                row()
                    .child(button(
                        format!("layout-apply-{index}"),
                        "Apply",
                        theme,
                        sink,
                        UiAction::ApplyLayoutTemplate(layout.name.clone()),
                        !props.busy,
                    ))
                    .child(button(
                        format!("layout-delete-{index}"),
                        "Delete",
                        theme,
                        sink,
                        UiAction::DeleteLayoutTemplate(layout.name.clone()),
                        !props.busy,
                    )),
            ),
        );
    }
    column().child(catalog).child(layouts).into_any_element()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_templates_cannot_be_launched() {
        assert!(!launchable(" ", None));
        assert!(!launchable("build", Some("Invalid command")));
        assert!(launchable("build", None));
        assert!(launchable("build", Some("")));
    }
}
