# herdr-terminal-view

Native GPUI 0.3.0 terminal using alacritty_terminal 0.26.0. All implementation
and tests are under `src/`; this crate does not launch a PTY or a second core.

Create the view on the GPUI thread after attaching through `CoreClient`:

```rust,ignore
let (_, stream) = client.terminal_attach(&attach_params).await?;
// On the GPUI thread, with the workspace's current settings and theme:
let terminal = cx.new(|cx| {
    TerminalView::new(
        stream,
        prefs.settings(),
        TerminalColors::from_herdr(&theme),
        window,
        cx,
    )
});
terminal.update(cx, |view, cx| {
    view.set_directory(cwd, home);
    view.focus(window, cx);
});
// Return terminal as a child of your pane.
```

Keep the core client's Tokio runtime alive. The view drains bounded DATA batches
on GPUI's executor, returns CREDIT, parses with `Term`/`Processor`, and cancels its
timer/detaches when the entity drops. `TerminalSession` is usable without GPUI for
protocol integrations. `TerminalView::preview` and `feed` display recorded output.

Enable `resize_notifications` and `size_control` when attaching. A leader sends a
changed desired size once. Both leaders and followers resize the emulator when
the core confirms SIZE_CONTROL, preserving parser ordering relative to DATA.
FOCUS follows pane focus and window activation. FACTS publishes effective default
foreground/background/cursor colors and cell dimensions in physical pixels.
Automatic terminal replies use AUTOMATIC_INPUT, never the user input channel.

`set_settings` applies changed preferences and colors at runtime. The owner
resolves the light/dark Herdr theme and calls it after an appearance change.
`set_directory` supplies the terminal's directory and home for relative links.
OSC 8 and detected URLs open through GPUI; paths use the system file opener.
`TerminalEvent::OpenLink` includes parsed line/column information for workspace
navigation. Title, bell, close and copy events are also exposed.

The default copy prefix is Ctrl+B. Install the workspace's configured prefix
with `set_prefix`, or set it to `None` and call `enter_copy_mode` from the
workspace's own Prefix+[ action. A doubled prefix sends the prefix to the app.
Copy mode captures immutable text, supports h/j/k/l, w/b/e and W/B/E, 0/$/^,
g/G, paragraphs, pages/half pages, v/V, / and ?, n/N, y/Enter and Escape/q.
Find preserves its query when closed; Enter visits older matches and Shift+Enter
visits newer matches, wrapping at either end. Searches include scrollback and
join soft-wrapped lines, with literal Unicode smart-case matching.

Primary pointer drags select locally even when terminal mouse reporting is on.
Double/triple click selects a word/line. Shift extends the selection. Copy on
select honors preferences. Wheel/trackpad gestures accumulate fractional rows;
Shift forces local scrolling instead of application mouse/alternate scrolling.
Cmd+C/V/F and macOS editing keys are handled before terminal key encoding.
Option-as-Alt sends the unaccented physical key as Meta only when no IME marked
text exists; ordinary text and active composition stay with native text input.
The IME interface uses UTF-16 ranges, paints pre-edit, and exposes candidate
geometry. Bracketed paste removes embedded ESC bytes to preserve its boundary.

Validation:

```sh
CARGO_NET_OFFLINE=true cargo test -p herdr-terminal-view
cargo clippy -p herdr-terminal-view --all-targets -- -D warnings
```

Tests cover encoders, Option/Meta, paste, contrast, links and locations, Unicode
composition ranges, search, copy navigation, split DATA parsing, synchronized
output timeout, and real framed CoreClient/AttachStream traffic over an in-memory
transport. Native window/GPU rendering and OS IME candidate interaction require
an application-hosted macOS smoke test; headless unit tests do not exercise them.
