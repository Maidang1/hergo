//! Dialog input contract: primary is the name, secondary is cwd/SSH target,
//! third is command/session. For NewWorkspace, toggle selects SSH and
//! selected_option is its machine; in local mode selected_option is a template.
//! A template preconfigured in DialogKind remains available for SSH workspaces.
use crate::{
    settings::{
        Field, button, column, control, heading, modal_focus, modal_navigation, modal_tab, muted,
        row, text_field, textarea_field,
    },
    state::{DialogKind, DialogState, UiAction, UiCommandSink, UiTheme, emit},
};
use gpui::{AnyElement, App, Entity, FocusHandle, SharedString, Window, div, prelude::*, px};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Inputs {
    primary: String,
    secondary: String,
    third: String,
    toggle: bool,
    option: Option<String>,
}
impl Inputs {
    fn from_state(state: &DialogState) -> Self {
        Self {
            primary: state.input.clone(),
            secondary: state.secondary_input.clone(),
            third: state.third_input.clone(),
            toggle: state.toggle,
            option: state.selected_option.clone(),
        }
    }
    fn action(&self) -> UiAction {
        UiAction::UpdateDialogInput {
            primary: self.primary.clone(),
            secondary: self.secondary.clone(),
            third: self.third.clone(),
            toggle: self.toggle,
            selected_option: self.option.clone(),
        }
    }
}
fn initial_inputs(state: &DialogState) -> Inputs {
    let mut inputs = Inputs::from_state(state);
    match &state.kind {
        Some(DialogKind::NewWorkspace {
            name,
            cwd,
            machine,
            template,
            command,
        }) => {
            if inputs.primary.is_empty() {
                inputs.primary.clone_from(name);
            }
            if inputs.secondary.is_empty() {
                inputs.secondary.clone_from(cwd);
            }
            if inputs.third.is_empty() {
                inputs.third.clone_from(command);
            }
            inputs.toggle |= machine.is_some();
            if inputs.option.is_none() {
                inputs
                    .option
                    .clone_from(if inputs.toggle { machine } else { template });
            }
        }
        Some(DialogKind::RenameWorkspace { current_name, .. }) if inputs.primary.is_empty() => {
            inputs.primary.clone_from(current_name);
        }
        Some(DialogKind::RenameTab { current_name, .. }) if inputs.primary.is_empty() => {
            inputs.primary.clone_from(current_name);
        }
        Some(DialogKind::RenamePane { current_title, .. }) if inputs.primary.is_empty() => {
            inputs.primary.clone_from(current_title);
        }
        Some(DialogKind::SaveLayoutTemplate { suggested_name }) if inputs.primary.is_empty() => {
            inputs.primary.clone_from(suggested_name);
        }
        Some(DialogKind::SetNetworkRelay { current }) if inputs.primary.is_empty() => {
            inputs.primary.clone_from(current);
        }
        Some(DialogKind::DeviceAccess {
            inbound,
            outbound,
            admin,
            ..
        }) => {
            if inputs.primary.is_empty() {
                inputs.primary.clone_from(inbound);
            }
            if inputs.secondary.is_empty() {
                inputs.secondary.clone_from(outbound);
            }
            inputs.toggle |= *admin;
        }
        Some(DialogKind::SpawnAgent { cwd, .. }) if inputs.secondary.is_empty() => {
            inputs.secondary.clone_from(cwd);
        }
        Some(DialogKind::EditHcTemplate {
            name,
            description,
            command,
            ..
        }) => {
            if inputs.primary.is_empty() {
                inputs.primary.clone_from(name);
            }
            if inputs.secondary.is_empty() {
                inputs.secondary.clone_from(description);
            }
            if inputs.third.is_empty() {
                inputs.third.clone_from(command);
            }
        }
        _ => {}
    }
    inputs
}
fn validation(kind: &DialogKind, inputs: &Inputs) -> Option<&'static str> {
    if [&inputs.primary, &inputs.secondary, &inputs.third]
        .into_iter()
        .any(|v| v.contains('\0'))
        || inputs.option.as_ref().is_some_and(|v| v.contains('\0'))
    {
        return Some("Input cannot contain NUL bytes.");
    }
    let enforces_single_line = !matches!(
        kind,
        DialogKind::SpawnAgent { .. }
            | DialogKind::SendToTerminal { .. }
            | DialogKind::EditHcTemplate { .. }
            | DialogKind::FileEditor { .. }
            | DialogKind::TerminalOutput { .. }
            | DialogKind::NetworkInviteCreated { .. }
            | DialogKind::ApiSchema { .. }
    );
    if enforces_single_line
        && ([&inputs.primary, &inputs.secondary, &inputs.third]
            .into_iter()
            .any(|v| v.contains(['\n', '\r']))
            || inputs
                .option
                .as_ref()
                .is_some_and(|v| v.contains(['\n', '\r'])))
    {
        return Some("Use a single line without control characters.");
    }
    match kind {
        DialogKind::NewWorkspace { .. }
            if inputs.toggle && inputs.option.as_deref().is_none_or(|v| v.trim().is_empty()) =>
        {
            Some("Enter an SSH machine name.")
        }
        DialogKind::RenameWorkspace { .. }
        | DialogKind::RenameTab { .. }
        | DialogKind::SaveLayoutTemplate { .. }
        | DialogKind::CreateNetworkInvite
            if inputs.primary.trim().is_empty() =>
        {
            Some("Enter a name.")
        }
        DialogKind::AddMachine
            if inputs.primary.trim().is_empty() || inputs.secondary.trim().is_empty() =>
        {
            Some("Enter a machine name and connection target.")
        }
        DialogKind::AddMachine
            if inputs
                .primary
                .chars()
                .any(|c| c.is_whitespace() || c == '/') =>
        {
            Some("Machine names cannot contain spaces or slashes.")
        }
        DialogKind::SetNetworkRelay { .. }
            if inputs.primary.trim().is_empty()
                || !(inputs.primary.trim().starts_with("https://")
                    || inputs.primary.trim().starts_with("http://")) =>
        {
            Some("Enter an http:// or https:// relay URL.")
        }
        DialogKind::DeviceAccess { .. }
            if inputs.primary.trim().is_empty() || inputs.secondary.trim().is_empty() =>
        {
            Some("Enter both inbound and outbound access scopes.")
        }
        DialogKind::EditLabels { .. }
            if inputs.primary.trim().is_empty()
                || inputs
                    .primary
                    .chars()
                    .any(|c| c.is_whitespace() || c == '=') =>
        {
            Some("Enter a non-empty label key without spaces or '='.")
        }
        DialogKind::EditHcTemplate { .. }
            if herdr_core_client::validate_template_name(inputs.primary.trim()).is_err() =>
        {
            Some("Enter a valid template name (alphanumeric, '-', '_').")
        }
        DialogKind::EditHcTemplate { .. } if inputs.third.trim().is_empty() => {
            Some("Enter a template command.")
        }
        DialogKind::WatchTerminal { .. }
            if !inputs.third.trim().is_empty()
                && inputs
                    .third
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .is_none_or(|t| !t.is_finite() || t <= 0.0) =>
        {
            Some("Timeout must be a positive number of seconds.")
        }
        _ => None,
    }
}
fn title(kind: &DialogKind) -> (&'static str, &'static str) {
    match kind {
        DialogKind::NewWorkspace { .. } => ("New workspace", "Create workspace"),
        DialogKind::RenameWorkspace { .. } => ("Rename workspace", "Rename"),
        DialogKind::RenameTab { .. } => ("Rename tab", "Rename"),
        DialogKind::RenamePane { .. } => ("Rename pane", "Rename"),
        DialogKind::SaveLayoutTemplate { .. } => ("Save layout template", "Save template"),
        DialogKind::ConfirmClosePane { .. } => ("Close pane?", "Close pane"),
        DialogKind::ConfirmCloseWorkspace { .. } => ("Close workspace?", "Close workspace"),
        DialogKind::AddMachine => ("Add machine", "Add machine"),
        DialogKind::CreateNetworkInvite => ("Create network invite", "Create invite"),
        DialogKind::HostedLogin => ("Join with hosted login", "Start login"),
        DialogKind::SetNetworkRelay { .. } => ("Set self-hosted relay", "Set relay"),
        DialogKind::DeviceAccess { .. } => ("Device access", "Update access"),
        DialogKind::SpawnAgent { .. } => ("Spawn agent / terminal", "Spawn"),
        DialogKind::SendToTerminal { .. } => ("Send message or keys", "Send"),
        DialogKind::WatchTerminal { .. } => ("Watch terminal", "Start watcher"),
        DialogKind::EditLabels { .. } => ("Edit terminal label", "Apply label"),
        DialogKind::EditHcTemplate { existing_name, .. } => {
            if existing_name.is_some() {
                ("Edit hc template", "Save template")
            } else {
                ("New hc template", "Create template")
            }
        }
        DialogKind::TerminalOutput { .. } => ("Terminal output", "Close"),
        DialogKind::NetworkInviteCreated { .. } => ("Network invite created", "Close"),
        DialogKind::FileEditor { .. } => ("File viewer & editor", "Close"),
        DialogKind::ApiSchema { .. } => ("herdr-core API schema", "Close"),
    }
}
fn has_submit_action(kind: &DialogKind) -> bool {
    !matches!(
        kind,
        DialogKind::TerminalOutput { .. }
            | DialogKind::NetworkInviteCreated { .. }
            | DialogKind::FileEditor { .. }
            | DialogKind::ApiSchema { .. }
    )
}

struct Form {
    inputs: Inputs,
    external: Inputs,
    kind: DialogKind,
    busy: bool,
    focus: FocusHandle,
}
#[derive(Clone, Copy)]
enum Slot {
    Primary,
    Secondary,
    Third,
    Option,
}

fn submit(form: &Entity<Form>, sink: &UiCommandSink, window: &mut Window, cx: &mut App) {
    let state = form.read(cx);
    if state.busy || validation(&state.kind, &state.inputs).is_some() {
        return;
    }
    let action = state.inputs.action();
    emit(sink, action, window, cx);
    emit(sink, UiAction::SubmitDialog, window, cx);
}

fn field(
    form: &Entity<Form>,
    slot: Slot,
    label: &str,
    placeholder: &str,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = form.read(cx);
    let value = match slot {
        Slot::Primary => &state.inputs.primary,
        Slot::Secondary => &state.inputs.secondary,
        Slot::Third => &state.inputs.third,
        Slot::Option => state.inputs.option.as_deref().unwrap_or(""),
    }
    .to_owned();
    let disabled = state.busy;
    let target = form.clone();
    let sender = sink.clone();
    let submit_form = form.clone();
    let submit_sink = sink.clone();
    let id = format!(
        "dialog-field-{}",
        match slot {
            Slot::Primary => "primary",
            Slot::Secondary => "secondary",
            Slot::Third => "third",
            Slot::Option => "option",
        }
    );
    let scope = gpui::SharedString::from(format!("dialog-inputs-{:?}", form.read(cx).kind));
    window.with_id(scope, |window| {
        text_field(
            Field {
                id,
                label,
                value: &value,
                placeholder,
                disabled,
                autofocus: matches!(slot, Slot::Primary),
            },
            window,
            cx,
            move |value, window, cx| {
                let action = target.update(cx, |form, cx| {
                    match slot {
                        Slot::Primary => form.inputs.primary = value,
                        Slot::Secondary => form.inputs.secondary = value,
                        Slot::Third => form.inputs.third = value,
                        Slot::Option => form.inputs.option = (!value.is_empty()).then_some(value),
                    }
                    cx.notify();
                    form.inputs.action()
                });
                emit(&sender, action, window, cx);
            },
            Some(Rc::new(move |_, window, cx| {
                submit(&submit_form, &submit_sink, window, cx)
            })),
        )
    })
}

pub fn render(
    state: &DialogState,
    theme: &UiTheme,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(kind) = &state.kind else {
        return div().into_any_element();
    };
    // Kind payload is stable for the lifetime of a dialog, including validation errors.
    let key = SharedString::from(format!("dialog-form-{kind:?}"));
    let focus = modal_focus(
        SharedString::from(format!("dialog-focus-{kind:?}")),
        window,
        cx,
    );
    let form = window.use_keyed_state(key, cx, |_, _| Form {
        inputs: initial_inputs(state),
        external: Inputs::from_state(state),
        kind: kind.clone(),
        busy: state.busy,
        focus,
    });
    form.update(cx, |form, _| {
        let external = Inputs::from_state(state);
        if form.external != external {
            form.inputs = external.clone();
            form.external = external;
        }
        form.busy = state.busy;
    });
    let inputs = form.read(cx).inputs.clone();
    let focus = form.read(cx).focus.clone();
    let (title, action_label) = title(kind);
    let mut body = column().id("dialog-body").min_h_0().overflow_y_scroll();
    match kind {
        DialogKind::NewWorkspace { template, .. } => {
            body = body.child(muted(
                theme,
                "Create a local or SSH workspace. Leave the command empty for the default shell.",
            ));
            let local_form = form.clone();
            let local_sink = sink.clone();
            let ssh_form = form.clone();
            let ssh_sink = sink.clone();
            body = body.child(
                row()
                    .child(
                        control(
                            "dialog-local",
                            "Local",
                            theme,
                            !state.busy,
                            move |window, cx| set_mode(&local_form, false, &local_sink, window, cx),
                        )
                        .when(!inputs.toggle, |el| el.bg(theme.palette.selected.to_rgba())),
                    )
                    .child(
                        control(
                            "dialog-ssh",
                            "SSH",
                            theme,
                            !state.busy,
                            move |window, cx| set_mode(&ssh_form, true, &ssh_sink, window, cx),
                        )
                        .when(inputs.toggle, |el| el.bg(theme.palette.selected.to_rgba())),
                    ),
            );
            body = body
                .child(field(
                    &form,
                    Slot::Primary,
                    "Workspace name",
                    "Optional",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    "Working directory",
                    "Default directory",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Option,
                    if inputs.toggle {
                        "SSH machine"
                    } else {
                        "hc template"
                    },
                    if inputs.toggle {
                        "Saved machine name"
                    } else {
                        "Optional template name"
                    },
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Third,
                    "Command",
                    "Default shell or template command",
                    sink,
                    window,
                    cx,
                ));
            if inputs.toggle
                && let Some(template) = template
            {
                body = body.child(muted(theme, format!("Template: {template}")));
            }
        }
        DialogKind::RenameWorkspace { .. } => {
            body = body.child(field(
                &form,
                Slot::Primary,
                "Workspace name",
                "Workspace name",
                sink,
                window,
                cx,
            ))
        }
        DialogKind::RenameTab { .. } => {
            body = body.child(field(
                &form,
                Slot::Primary,
                "Tab name",
                "Tab name",
                sink,
                window,
                cx,
            ))
        }
        DialogKind::RenamePane { .. } => {
            body = body.child(field(
                &form,
                Slot::Primary,
                "Pane title",
                "Empty restores automatic title",
                sink,
                window,
                cx,
            ))
        }
        DialogKind::SaveLayoutTemplate { .. } => {
            body = body.child(field(
                &form,
                Slot::Primary,
                "Template name",
                "My layout",
                sink,
                window,
                cx,
            ))
        }
        DialogKind::ConfirmClosePane { agent, .. } => {
            body = body.child(muted(
                theme,
                if agent.is_empty() {
                    "The pane will close and its running program will stop.".into()
                } else {
                    format!("{agent} will stop when this pane closes.")
                },
            ))
        }
        DialogKind::ConfirmCloseWorkspace {
            name, live_count, ..
        } => {
            body = body.child(muted(
                theme,
                format!("Close “{name}” and stop {live_count} running terminal(s)?"),
            ))
        }
        DialogKind::AddMachine => {
            body = body
                .child(field(
                    &form,
                    Slot::Primary,
                    "Machine name",
                    "build-server",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    if inputs.toggle {
                        "Connection command (--via)"
                    } else {
                        "SSH target"
                    },
                    if inputs.toggle {
                        "Command that runs a shell remotely"
                    } else {
                        "user@host or SSH config host"
                    },
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Third,
                    "Remote session",
                    "Default session",
                    sink,
                    window,
                    cx,
                ));
            body = body
                .child(toggle(
                    &form,
                    "Use a --via command",
                    theme,
                    sink,
                    state.busy,
                    inputs.toggle,
                ))
                .child(flag_toggle(
                    "machine-temporary",
                    "Temporary sandbox",
                    theme,
                    sink,
                    state.busy,
                    state.flags.get("temporary").copied().unwrap_or(false),
                    "temporary",
                ));
        }
        DialogKind::CreateNetworkInvite => {
            body = body
                .child(field(
                    &form,
                    Slot::Primary,
                    "Invite name",
                    "Device name",
                    sink,
                    window,
                    cx,
                ))
                .child(extra_field(
                    "invite-inbound",
                    "Inbound scope (optional)",
                    "everyone, nobody, or list",
                    state.extra.get("inbound").map(String::as_str).unwrap_or(""),
                    state.busy,
                    "inbound",
                    sink,
                    window,
                    cx,
                ))
                .child(extra_field(
                    "invite-outbound",
                    "Outbound scope (optional)",
                    "everyone, off, or list",
                    state
                        .extra
                        .get("outbound")
                        .map(String::as_str)
                        .unwrap_or(""),
                    state.busy,
                    "outbound",
                    sink,
                    window,
                    cx,
                ))
                .child(extra_field(
                    "invite-ttl",
                    "Invite TTL (optional)",
                    "e.g. 24h or 7d",
                    state.extra.get("ttl").map(String::as_str).unwrap_or(""),
                    state.busy,
                    "ttl",
                    sink,
                    window,
                    cx,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .child(toggle(
                            &form,
                            "Temporary device access",
                            theme,
                            sink,
                            state.busy,
                            inputs.toggle,
                        ))
                        .child(flag_toggle(
                            "invite-admin",
                            "Admin",
                            theme,
                            sink,
                            state.busy,
                            state.flags.get("admin").copied().unwrap_or(false),
                            "admin",
                        ))
                        .child(flag_toggle(
                            "invite-hidden",
                            "Hidden",
                            theme,
                            sink,
                            state.busy,
                            state.flags.get("hidden").copied().unwrap_or(false),
                            "hidden",
                        )),
                );
        }
        DialogKind::HostedLogin => {
            body = body
                .child(muted(
                    theme,
                    "Approve this device in your browser. Leave fields empty to use defaults.",
                ))
                .child(field(
                    &form,
                    Slot::Primary,
                    "Device name (optional)",
                    "This Mac",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    "Cloud URL override (optional)",
                    "https://cloud.herdr.dev",
                    sink,
                    window,
                    cx,
                ))
                .child(button(
                    "hosted-login-cancel",
                    "Cancel pending login",
                    theme,
                    sink,
                    UiAction::CancelHostedLogin,
                    !state.busy,
                ));
        }
        DialogKind::SetNetworkRelay { .. } => {
            body = body
                .child(muted(
                    theme,
                    "Replaces this network's self-hosted relay endpoint.",
                ))
                .child(field(
                    &form,
                    Slot::Primary,
                    "Relay URL",
                    "https://relay.example",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    "Claim token (optional)",
                    "Relay claim token",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Third,
                    "QAD UDP port (optional)",
                    "e.g. 7840",
                    sink,
                    window,
                    cx,
                ))
                .child(extra_field(
                    "relay-ca-sha256",
                    "TLS CA SHA-256 pin (optional)",
                    "hex fingerprint",
                    state
                        .extra
                        .get("ca_sha256")
                        .map(String::as_str)
                        .unwrap_or(""),
                    state.busy,
                    "ca_sha256",
                    sink,
                    window,
                    cx,
                ));
        }
        DialogKind::DeviceAccess { name, .. } => {
            body = body
                .child(muted(theme, format!("Update access rules for “{name}”.")))
                .child(field(
                    &form,
                    Slot::Primary,
                    "Inbound scope",
                    "everyone, nobody, or names/keys",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    "Outbound scope",
                    "everyone, off, or names/keys",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Third,
                    "Extend expiry (optional)",
                    "e.g. 2h or 7d",
                    sink,
                    window,
                    cx,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .child(toggle(
                            &form,
                            "Network admin",
                            theme,
                            sink,
                            state.busy,
                            inputs.toggle,
                        ))
                        .child(flag_toggle(
                            "device-no-expiry",
                            "Remove expiry",
                            theme,
                            sink,
                            state.busy,
                            state.flags.get("no_expiry").copied().unwrap_or(false),
                            "no_expiry",
                        )),
                );
        }
        DialogKind::SpawnAgent {
            parent,
            template,
            machine,
            ..
        } => {
            if let Some(p) = parent {
                body = body.child(muted(theme, format!("Spawning child of {p}")));
            }
            let template_val = state
                .extra
                .get("template")
                .map(String::as_str)
                .or(template.as_deref())
                .unwrap_or("");
            let machine_val = state
                .extra
                .get("machine")
                .map(String::as_str)
                .or(machine.as_deref())
                .unwrap_or("");
            body = body
                .child(field(
                    &form,
                    Slot::Primary,
                    "Agent name (optional)",
                    "reviewer",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    "Working directory",
                    "/path/to/repo",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Third,
                    "Command or initial message",
                    "claude or shell command",
                    sink,
                    window,
                    cx,
                ))
                .child(extra_field(
                    "spawn-template",
                    "hc template (optional)",
                    "template name",
                    template_val,
                    state.busy,
                    "template",
                    sink,
                    window,
                    cx,
                ))
                .child(extra_field(
                    "spawn-machine",
                    "Machine (optional, empty = local)",
                    "remote-host",
                    machine_val,
                    state.busy,
                    "machine",
                    sink,
                    window,
                    cx,
                ))
                .child(extra_field(
                    "spawn-env",
                    "Environment (comma-separated K=V)",
                    "RUST_LOG=info",
                    state.extra.get("env").map(String::as_str).unwrap_or(""),
                    state.busy,
                    "env",
                    sink,
                    window,
                    cx,
                ))
                .child(extra_field(
                    "spawn-labels",
                    "Labels (comma-separated k=v)",
                    "role=reviewer",
                    state.extra.get("labels").map(String::as_str).unwrap_or(""),
                    state.busy,
                    "labels",
                    sink,
                    window,
                    cx,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .child(flag_toggle(
                            "spawn-keep",
                            "Keep after loss",
                            theme,
                            sink,
                            state.busy,
                            state.flags.get("keep").copied().unwrap_or(false),
                            "keep",
                        ))
                        .child(flag_toggle(
                            "spawn-rm",
                            "Auto-remove (--rm)",
                            theme,
                            sink,
                            state.busy,
                            state.flags.get("rm").copied().unwrap_or(false),
                            "rm",
                        ))
                        .child(flag_toggle(
                            "spawn-outlive",
                            "Outlive parent",
                            theme,
                            sink,
                            state.busy,
                            state.flags.get("outlive_parent").copied().unwrap_or(false),
                            "outlive_parent",
                        ))
                        .child(flag_toggle(
                            "spawn-no-notify",
                            "Mute notifications",
                            theme,
                            sink,
                            state.busy,
                            state.flags.get("no_notify").copied().unwrap_or(false),
                            "no_notify",
                        )),
                );
        }
        DialogKind::SendToTerminal {
            address,
            is_blocked,
            default_keys,
        } => {
            let keys_mode = state
                .flags
                .get("keys_mode")
                .copied()
                .unwrap_or(*default_keys);
            body = body.child(muted(theme, format!("Target terminal: {address}")));
            if *is_blocked {
                body = body.child(
                    muted(
                        theme,
                        "Program is currently blocked — consider sending keys (e.g. ctrl+c or enter) or enabling force.",
                    )
                    .text_color(theme.palette.warning),
                );
            }
            body = body.child(flag_toggle(
                "send-keys-mode",
                "Send key sequence instead of text",
                theme,
                sink,
                state.busy,
                keys_mode,
                "keys_mode",
            ));
            if keys_mode {
                body = body.child(field(
                    &form,
                    Slot::Primary,
                    "Keys (space-separated)",
                    "ctrl+c enter or y enter",
                    sink,
                    window,
                    cx,
                ));
            } else {
                body = body
                    .child(extra_textarea(
                        "send-message-body",
                        "Message text",
                        "Instruction or prompt text…",
                        state
                            .extra
                            .get("message")
                            .map(String::as_str)
                            .unwrap_or(&inputs.primary),
                        px(96.),
                        state.busy,
                        "message",
                        sink,
                        window,
                        cx,
                    ))
                    .child(field(
                        &form,
                        Slot::Secondary,
                        "Require status word (optional)",
                        "e.g. idle or blocked",
                        sink,
                        window,
                        cx,
                    ))
                    .child(
                        row()
                            .flex_wrap()
                            .child(flag_toggle(
                                "send-force",
                                "Force send",
                                theme,
                                sink,
                                state.busy,
                                state.flags.get("force").copied().unwrap_or(false),
                                "force",
                            ))
                            .child(flag_toggle(
                                "send-wait",
                                "Wait for completion",
                                theme,
                                sink,
                                state.busy,
                                state.flags.get("wait").copied().unwrap_or(false),
                                "wait",
                            )),
                    );
            }
        }
        DialogKind::WatchTerminal { address } => {
            body = body
                .child(muted(theme, format!("Target terminal: {address}")))
                .child(field(
                    &form,
                    Slot::Primary,
                    "Output regex (optional)",
                    "DONE|READY",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    "Children policy (optional)",
                    "any, all, or blank",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Third,
                    "Timeout in seconds (optional)",
                    "e.g. 120",
                    sink,
                    window,
                    cx,
                ));
        }
        DialogKind::EditLabels { address } => {
            body = body
                .child(muted(
                    theme,
                    format!("Terminal: {address} · leave value empty to remove key."),
                ))
                .child(field(
                    &form,
                    Slot::Primary,
                    "Label key",
                    "role",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    "Label value (empty = remove)",
                    "reviewer",
                    sink,
                    window,
                    cx,
                ));
        }
        DialogKind::EditHcTemplate {
            body: initial_body, ..
        } => {
            let body_val = state
                .extra
                .get("body")
                .map(String::as_str)
                .unwrap_or(initial_body.as_str());
            body = body
                .child(field(
                    &form,
                    Slot::Primary,
                    "Template name",
                    "reviewer",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Secondary,
                    "Description",
                    "Code review helper",
                    sink,
                    window,
                    cx,
                ))
                .child(field(
                    &form,
                    Slot::Third,
                    "Command",
                    "claude",
                    sink,
                    window,
                    cx,
                ))
                .child(extra_textarea(
                    "template-prompt-body",
                    "Template markdown body",
                    "Instructions appended to spawned agent prompt…",
                    body_val,
                    px(140.),
                    state.busy,
                    "body",
                    sink,
                    window,
                    cx,
                ));
        }
        DialogKind::TerminalOutput {
            address,
            text,
            complete,
            why,
        } => {
            let status = if *complete {
                format!("Complete history for {address}")
            } else {
                format!(
                    "Partial history for {address} ({})",
                    why.as_deref().unwrap_or("truncated")
                )
            };
            body = body
                .child(muted(theme, status))
                .child(
                    div()
                        .id("dialog-terminal-output-scroll")
                        .w_full()
                        .max_h(px(320.))
                        .overflow_y_scroll()
                        .p(px(10.))
                        .rounded(px(6.))
                        .bg(gpui::Hsla::from(theme.palette.shell))
                        .border_1()
                        .border_color(theme.palette.border)
                        .font_family("monospace")
                        .text_size(px(11.5))
                        .text_color(theme.palette.text)
                        .child(if text.is_empty() {
                            "(no output recorded)".to_owned()
                        } else {
                            text.clone()
                        }),
                )
                .child(button(
                    "dialog-copy-term-output",
                    "Copy output",
                    theme,
                    sink,
                    UiAction::CopyText(text.clone()),
                    !text.is_empty(),
                ));
        }
        DialogKind::NetworkInviteCreated {
            id,
            token,
            admin,
            expires_at,
            qr_svg,
            os_warning,
        } => {
            body = body
                .child(muted(
                    theme,
                    format!(
                        "Invite {id} · {} · expires at Unix {expires_at}",
                        if *admin { "Admin" } else { "Member" }
                    ),
                ))
                .when_some(
                    qr_svg
                        .as_deref()
                        .filter(|s| s.trim_start().starts_with('<')),
                    |d, svg| {
                        let image = Arc::new(gpui::Image::from_bytes(
                            gpui::ImageFormat::Svg,
                            svg.as_bytes().to_vec(),
                        ));
                        d.child(
                            div()
                                .p(px(8.))
                                .rounded(px(6.))
                                .bg(gpui::white())
                                .self_start()
                                .child(gpui::img(gpui::ImageSource::Image(image)).size(px(160.))),
                        )
                    },
                )
                .child(
                    div()
                        .p(px(8.))
                        .rounded(px(6.))
                        .bg(gpui::Hsla::from(theme.palette.shell))
                        .border_1()
                        .border_color(theme.palette.border)
                        .font_family("monospace")
                        .text_size(px(11.5))
                        .child(token.clone()),
                )
                .when_some(os_warning.clone(), |d, warn| {
                    d.child(muted(theme, warn).text_color(theme.palette.warning))
                })
                .child(button(
                    "invite-created-copy-token",
                    "Copy invite token",
                    theme,
                    sink,
                    UiAction::CopyText(token.clone()),
                    !token.is_empty(),
                ));
        }
        DialogKind::FileEditor {
            machine,
            path,
            cwd,
            content,
            lines,
            loading,
        } => {
            let current_content = state
                .extra
                .get("content")
                .map(String::as_str)
                .unwrap_or(content.as_str());
            let old_text = state.extra.get("old").cloned().unwrap_or_default();
            let new_text = state.extra.get("new").cloned().unwrap_or_default();
            body = body.child(muted(
                theme,
                format!(
                    "{}{} · {lines} lines",
                    machine
                        .as_deref()
                        .map(|m| format!("{m}:"))
                        .unwrap_or_default(),
                    path
                ),
            ));
            if *loading {
                body = body.child(crate::motion::loading_row(
                    theme.palette.working,
                    theme.palette.secondary,
                    "Reading remote/local file…",
                ));
            } else {
                body = body
                    .child(extra_textarea(
                        "file-editor-content",
                        "File contents (file.write)",
                        "",
                        current_content,
                        px(180.),
                        state.busy,
                        "content",
                        sink,
                        window,
                        cx,
                    ))
                    .child(button(
                        "file-editor-save-full",
                        "Save full file",
                        theme,
                        sink,
                        UiAction::SaveFileWrite {
                            machine: machine.clone(),
                            path: path.clone(),
                            cwd: cwd.clone(),
                            content: current_content.to_owned(),
                        },
                        !state.busy,
                    ))
                    .child(extra_textarea(
                        "file-editor-old",
                        "Exact search snippet (file.edit old)",
                        "Exact text to replace",
                        &old_text,
                        px(64.),
                        state.busy,
                        "old",
                        sink,
                        window,
                        cx,
                    ))
                    .child(extra_textarea(
                        "file-editor-new",
                        "Replacement snippet (file.edit new)",
                        "Replacement text",
                        &new_text,
                        px(64.),
                        state.busy,
                        "new",
                        sink,
                        window,
                        cx,
                    ))
                    .child(button(
                        "file-editor-apply-edit",
                        "Apply exact edit",
                        theme,
                        sink,
                        UiAction::ApplyFileEdit {
                            machine: machine.clone(),
                            path: path.clone(),
                            cwd: cwd.clone(),
                            old: old_text.clone(),
                            new: new_text,
                        },
                        !state.busy && !old_text.is_empty(),
                    ));
            }
        }
        DialogKind::ApiSchema {
            version,
            method_count,
            methods,
            raw_json,
        } => {
            let filter_q = inputs.primary.trim().to_ascii_lowercase();
            let filtered: Vec<&String> = methods
                .iter()
                .filter(|m| filter_q.is_empty() || m.to_ascii_lowercase().contains(&filter_q))
                .collect();
            body = body
                .child(muted(
                    theme,
                    format!("OpenRPC {version} · {method_count} methods"),
                ))
                .child(field(
                    &form,
                    Slot::Primary,
                    "Filter methods",
                    "terminal., machine., network., …",
                    sink,
                    window,
                    cx,
                ))
                .child(
                    div()
                        .id("api-schema-methods-scroll")
                        .w_full()
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .p(px(8.))
                        .rounded(px(6.))
                        .bg(gpui::Hsla::from(theme.palette.shell))
                        .border_1()
                        .border_color(theme.palette.border)
                        .font_family("monospace")
                        .text_size(px(11.5))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(filtered.into_iter().map(|m| div().child(m.clone()))),
                )
                .child(button(
                    "api-schema-copy",
                    "Copy raw OpenRPC JSON",
                    theme,
                    sink,
                    UiAction::CopyText(raw_json.clone()),
                    !raw_json.is_empty(),
                ));
        }
    }
    if let Some(info) = state.info.as_deref() {
        body = body.child(muted(theme, info.to_owned()));
    }
    if let Some(error) = state.error.as_deref().or_else(|| validation(kind, &inputs)) {
        body = body.child(muted(theme, error.to_owned()).text_color(theme.palette.danger));
    }
    if state.busy {
        body = body.child(crate::motion::loading_row(
            theme.palette.working,
            theme.palette.secondary,
            "Working…",
        ));
    }
    let valid = !state.busy && validation(kind, &inputs).is_none();
    let submit_form = form.clone();
    let submit_sink = sink.clone();
    let keys_form = form.clone();
    let keys_sink = sink.clone();
    let backdrop_sink = sink.clone();
    let action_form = form.clone();
    let action_sink = sink.clone();
    let busy = state.busy;
    div()
        .id("dialog-overlay")
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(gpui::rgba(0x00000080))
        .occlude()
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            if !busy {
                emit(&backdrop_sink, UiAction::CloseDialog, window, cx);
            }
        })
        .child(crate::motion::enter_slide_y(
            column()
                .id("dialog-modal")
                .role(gpui::Role::Dialog)
                .aria_label(title)
                .track_focus(&focus)
                .tab_group()
                .map(|el| {
                    modal_navigation(el, &focus, move |window, cx| {
                        if !action_form.read(cx).busy {
                            emit(&action_sink, UiAction::CloseDialog, window, cx);
                        }
                    })
                })
                .w(px(520.))
                .max_w_full()
                .max_h_full()
                .p_5()
                .bg(theme.palette.elevated.to_rgba())
                .text_color(theme.palette.text)
                .text_size(px(13.))
                .rounded(px(theme.shape.dialog))
                .border_1()
                .border_color(theme.palette.border)
                .on_click(|_, _, cx| cx.stop_propagation())
                .capture_key_down(
                    move |event, window, cx| match event.keystroke.key.as_str() {
                        "escape" => {
                            cx.stop_propagation();
                            if !keys_form.read(cx).busy {
                                emit(&keys_sink, UiAction::CloseDialog, window, cx);
                            }
                        }
                        "tab" => {
                            cx.stop_propagation();
                            let focus = keys_form.read(cx).focus.clone();
                            modal_tab(&focus, event.keystroke.modifiers.shift, window, cx);
                        }
                        _ => {}
                    },
                )
                // Inputs handle Enter through InputEvent after IME composition commits.
                // Stop its propagated action before it reaches the raw handler
                // below and submits the form a second time.
                .on_action(|_: &gpui_component::input::Enter, _, cx| cx.stop_propagation())
                .on_key_down({
                    let form = form.clone();
                    let sink = sink.clone();
                    move |event, window, cx| {
                        if event.keystroke.key == "enter" {
                            cx.stop_propagation();
                            submit(&form, &sink, window, cx);
                        }
                    }
                })
                .child(heading(title))
                .child(body)
                .child(
                    row()
                        .justify_end()
                        .child(button(
                            "dialog-cancel",
                            if has_submit_action(kind) {
                                "Cancel · Esc"
                            } else {
                                "Close · Esc"
                            },
                            theme,
                            sink,
                            UiAction::CloseDialog,
                            !state.busy,
                        ))
                        .when(has_submit_action(kind), |r| {
                            r.child(control(
                                "dialog-submit",
                                action_label,
                                theme,
                                valid,
                                move |window, cx| submit(&submit_form, &submit_sink, window, cx),
                            ))
                        }),
                ),
            SharedString::from(format!("dialog-enter-{kind:?}")),
            crate::motion::OVERLAY_ENTER,
            8.0,
        ))
        .into_any_element()
}

fn set_mode(
    form: &Entity<Form>,
    ssh: bool,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) {
    let action = form.update(cx, |form, cx| {
        if form.busy {
            return None;
        }
        if form.inputs.toggle != ssh {
            form.inputs.toggle = ssh;
            form.inputs.option = None;
        }
        cx.notify();
        Some(form.inputs.action())
    });
    if let Some(action) = action {
        emit(sink, action, window, cx);
    }
}
fn toggle(
    form: &Entity<Form>,
    label: &str,
    theme: &UiTheme,
    sink: &UiCommandSink,
    busy: bool,
    checked: bool,
) -> AnyElement {
    let form = form.clone();
    let sender = sink.clone();
    control(
        format!("dialog-toggle-{label}"),
        format!("{label}: {}", if checked { "On" } else { "Off" }),
        theme,
        !busy,
        move |window, cx| {
            let action = form.update(cx, |form, cx| {
                if form.busy {
                    return None;
                }
                form.inputs.toggle = !form.inputs.toggle;
                cx.notify();
                Some(form.inputs.action())
            });
            if let Some(action) = action {
                emit(&sender, action, window, cx);
            }
        },
    )
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn extra_field(
    id: &str,
    label: &str,
    placeholder: &str,
    value: &str,
    disabled: bool,
    extra_key: &'static str,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let sender = sink.clone();
    text_field(
        Field {
            id: id.to_owned(),
            label,
            value,
            placeholder,
            disabled,
            autofocus: false,
        },
        window,
        cx,
        move |val, window, cx| {
            emit(
                &sender,
                UiAction::SetDialogExtra {
                    key: extra_key.to_owned(),
                    value: val,
                },
                window,
                cx,
            );
        },
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn extra_textarea(
    id: &str,
    label: &str,
    placeholder: &str,
    value: &str,
    height: gpui::Pixels,
    disabled: bool,
    extra_key: &'static str,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let sender = sink.clone();
    textarea_field(
        Field {
            id: id.to_owned(),
            label,
            value,
            placeholder,
            disabled,
            autofocus: false,
        },
        height,
        window,
        cx,
        move |val, window, cx| {
            emit(
                &sender,
                UiAction::SetDialogExtra {
                    key: extra_key.to_owned(),
                    value: val,
                },
                window,
                cx,
            );
        },
    )
}

fn flag_toggle(
    id: &str,
    label: &str,
    theme: &UiTheme,
    sink: &UiCommandSink,
    busy: bool,
    checked: bool,
    flag_key: &'static str,
) -> AnyElement {
    let sender = sink.clone();
    control(
        id,
        format!("{label}: {}", if checked { "On" } else { "Off" }),
        theme,
        !busy,
        move |window, cx| {
            emit(
                &sender,
                UiAction::SetDialogFlag {
                    key: flag_key.to_owned(),
                    value: !checked,
                },
                window,
                cx,
            );
        },
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn update_action_preserves_all_fields_and_explicit_clears() {
        let inputs = Inputs {
            primary: "Build".into(),
            secondary: "/work".into(),
            third: "make test".into(),
            toggle: true,
            option: Some("remote".into()),
        };
        let UiAction::UpdateDialogInput {
            primary,
            secondary,
            third,
            toggle,
            selected_option,
        } = inputs.action()
        else {
            panic!("dialog edits must use UpdateDialogInput");
        };
        assert_eq!(
            (primary, secondary, third, toggle, selected_option),
            (
                "Build".into(),
                "/work".into(),
                "make test".into(),
                true,
                Some("remote".into())
            )
        );
        let cleared = Inputs::from_state(&DialogState::default());
        assert_eq!(cleared.option, None);
        assert!(!cleared.toggle);
        assert!(cleared.primary.is_empty());
    }

    #[test]
    fn all_dialog_kinds_have_actions_and_confirmation_needs_no_name() {
        let kinds = [
            DialogKind::NewWorkspace {
                name: String::new(),
                cwd: String::new(),
                machine: None,
                template: None,
                command: String::new(),
            },
            DialogKind::RenameWorkspace {
                space_id: "s1".into(),
                current_name: "Work".into(),
            },
            DialogKind::RenamePane {
                pane_id: "t1".into(),
                current_title: "Shell".into(),
            },
            DialogKind::SaveLayoutTemplate {
                suggested_name: "Layout".into(),
            },
            DialogKind::ConfirmClosePane {
                pane_id: "t1".into(),
                agent: "Agent".into(),
            },
            DialogKind::ConfirmCloseWorkspace {
                space_id: "s1".into(),
                name: "Work".into(),
                live_count: 2,
            },
            DialogKind::AddMachine,
            DialogKind::CreateNetworkInvite,
            DialogKind::HostedLogin,
            DialogKind::SetNetworkRelay {
                current: String::new(),
            },
            DialogKind::DeviceAccess {
                machine: "abc".into(),
                name: "Laptop".into(),
                inbound: "everyone".into(),
                outbound: "everyone".into(),
                admin: false,
            },
            DialogKind::SpawnAgent {
                parent: None,
                template: None,
                machine: None,
                cwd: String::new(),
            },
            DialogKind::SendToTerminal {
                address: "t1".into(),
                is_blocked: false,
                default_keys: false,
            },
            DialogKind::WatchTerminal {
                address: "t1".into(),
            },
            DialogKind::EditLabels {
                address: "t1".into(),
            },
            DialogKind::EditHcTemplate {
                existing_name: None,
                name: "rev".into(),
                description: String::new(),
                command: "claude".into(),
                body: String::new(),
            },
            DialogKind::TerminalOutput {
                address: "t1".into(),
                text: String::new(),
                complete: true,
                why: None,
            },
            DialogKind::NetworkInviteCreated {
                id: "inv1".into(),
                token: "tok".into(),
                admin: false,
                expires_at: 100,
                qr_svg: None,
                os_warning: None,
            },
            DialogKind::FileEditor {
                machine: None,
                path: "README.md".into(),
                cwd: None,
                content: String::new(),
                lines: 1,
                loading: false,
            },
            DialogKind::ApiSchema {
                version: "1.0.0".into(),
                method_count: 1,
                methods: vec!["server.status".into()],
                raw_json: "{}".into(),
            },
        ];
        for kind in &kinds {
            let (heading, action) = title(kind);
            assert!(!heading.is_empty() && !action.is_empty());
        }
        let mut inputs = Inputs::from_state(&DialogState::default());
        assert!(validation(&kinds[4], &inputs).is_none());
        assert!(validation(&kinds[5], &inputs).is_none());
        inputs.toggle = true;
        assert!(validation(&kinds[0], &inputs).is_some());
        inputs.option = Some("remote".into());
        assert!(validation(&kinds[0], &inputs).is_none());
    }

    #[test]
    fn seeds_payload_without_overwriting_explicit_inputs() {
        let state = DialogState {
            kind: Some(DialogKind::NewWorkspace {
                name: "Build".into(),
                cwd: "/src".into(),
                machine: Some("remote".into()),
                template: Some("agent".into()),
                command: "make".into(),
            }),
            input: "Custom".into(),
            ..Default::default()
        };
        let inputs = initial_inputs(&state);
        assert_eq!(inputs.primary, "Custom");
        assert_eq!(inputs.secondary, "/src");
        assert!(inputs.toggle);
        assert_eq!(inputs.option.as_deref(), Some("remote"));
    }
    #[test]
    fn validation_distinguishes_automatic_titles_and_required_names() {
        let inputs = initial_inputs(&DialogState::default());
        assert!(
            validation(
                &DialogKind::RenamePane {
                    pane_id: "t1".into(),
                    current_title: "x".into()
                },
                &inputs
            )
            .is_none()
        );
        assert!(validation(&DialogKind::CreateNetworkInvite, &inputs).is_some());
        assert!(validation(&DialogKind::AddMachine, &inputs).is_some());
        let mut invalid = inputs;
        invalid.primary = "bad\nname".into();
        assert!(
            validation(
                &DialogKind::SaveLayoutTemplate {
                    suggested_name: String::new()
                },
                &invalid
            )
            .is_some()
        );
        // EditLabels rejects '=' and empty keys; EditHcTemplate validates name + command;
        // FileEditor allows multiline content.
        assert!(
            validation(
                &DialogKind::EditLabels {
                    address: "t1".into()
                },
                &Inputs {
                    primary: "bad=key".into(),
                    ..Inputs::from_state(&DialogState::default())
                }
            )
            .is_some()
        );
        assert!(
            validation(
                &DialogKind::FileEditor {
                    machine: None,
                    path: "a.rs".into(),
                    cwd: None,
                    content: String::new(),
                    lines: 1,
                    loading: false,
                },
                &invalid
            )
            .is_none()
        );
    }
}
