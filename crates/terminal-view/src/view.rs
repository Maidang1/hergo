use crate::{
    colors::TerminalColors,
    copy_mode::CopyMode,
    element::TerminalElement,
    find::FindState,
    keys::{encode_key, encode_paste, encode_wheel},
    links::{LinkTarget, detect_links},
    session::{GridSize, TerminalSession},
    text::{InputBuffer, TextSnapshot},
};
use alacritty_terminal::{
    event::{Event, WindowSize},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as TermPoint, Side},
    selection::{Selection, SelectionType},
    term::TermMode,
    vte::ansi::{Color as AnsiColor, NamedColor, Rgb},
};
use gpui::{
    Animation, AnimationExt as _, App, Bounds, ClipboardEntry, ClipboardItem, Context,
    EventEmitter, ExternalPaths, FocusHandle, Focusable, KeyDownEvent, Keystroke, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    ShapedLine, SharedString, Subscription, Task, TimedTransformation, Transformation, Window, div,
    ease_out_quint, prelude::*, px,
};
use herdr_core_client::{AttachStream, ClientError, CoreClient, Display, SizeControl};
use herdr_design::Color;
use herdr_prefs::Settings;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Notify;

#[derive(Clone, Debug)]
pub enum TerminalEvent {
    Title(String),
    Bell,
    Closed,
    Copied(String),
    OpenLink(LinkTarget),
}
impl EventEmitter<TerminalEvent> for TerminalView {}

#[derive(Clone, Debug)]
pub(crate) struct Notice {
    text: String,
    kind: NoticeKind,
    until: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoticeKind {
    Busy,
    Error,
}

const FIND_REFRESH_INTERVAL: Duration = Duration::from_millis(120);

/// Put this value in a GPUI Entity. Every mutation and all parsing occur on the
/// UI thread; the attach client handles socket IO on its own Tokio runtime.
pub struct TerminalView {
    pub(crate) session: TerminalSession,
    pub(crate) settings: Settings,
    pub(crate) colors: TerminalColors,
    pub(crate) font: gpui::Font,
    pub(crate) contrast_cache: HashMap<(Color, Color), Color>,
    pub(crate) focus: FocusHandle,
    pub(crate) find: FindState,
    pub(crate) copy_mode: Option<CopyMode>,
    pub(crate) input: InputBuffer,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) cell: gpui::Size<Pixels>,
    pub(crate) input_origin: Point<Pixels>,
    pub(crate) input_layout: Option<ShapedLine>,
    pub(crate) focused: bool,
    pub(crate) blink_on: bool,
    pub(crate) blink_at: Instant,
    pub(crate) copied_until: Option<Instant>,
    pub(crate) notice: Option<Notice>,
    pub(crate) core_client: Option<Arc<CoreClient>>,
    pub(crate) hover_points: BTreeSet<TermPoint>,
    pub(crate) hover_target: Option<LinkTarget>,
    hover_point: Option<TermPoint>,
    pub(crate) find_visible: BTreeMap<TermPoint, bool>,
    pub(crate) find_visible_key: Option<(u64, Option<usize>, usize, usize)>,
    find_refresh_pending: bool,
    find_refresh_at: Instant,
    pub(crate) frame_cache: Option<Arc<crate::element::TerminalFrame>>,
    pub(crate) frame_dirty: bool,
    pub(crate) cwd: PathBuf,
    pub(crate) home: Option<PathBuf>,
    dragging: bool,
    observing: bool,
    scroll_remainder: f32,
    prefix: Option<Keystroke>,
    pub(crate) prefix_pending: bool,
    last_display: Option<(Color, Color, Color, [u32; 2])>,
    wake_local: Arc<Notify>,
    _timer: Task<()>,
    _subscriptions: Vec<Subscription>,
}
impl TerminalView {
    pub fn new(
        stream: AttachStream,
        settings: Settings,
        colors: TerminalColors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(Some(stream), settings, colors, window, cx)
    }
    pub fn preview(
        settings: Settings,
        colors: TerminalColors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(None, settings, colors, window, cx)
    }
    fn build(
        stream: Option<AttachStream>,
        settings: Settings,
        colors: TerminalColors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let subscriptions = vec![
            cx.on_focus(&focus, window, |view, window, cx| {
                view.sync_focus(window);
                cx.notify();
            }),
            cx.on_blur(&focus, window, |view, window, cx| {
                view.sync_focus(window);
                cx.notify();
            }),
            cx.observe_window_activation(window, |view, window, cx| {
                view.sync_focus(window);
                cx.notify();
            }),
        ];
        let wake = stream.as_ref().map(AttachStream::notifier);
        let wake_local = Arc::new(Notify::new());
        let task_wake = Arc::clone(&wake_local);
        let timer = cx.spawn(async move |weak, cx| {
            loop {
                let deadline = match weak.update(cx, |view, cx| view.tick(cx)) {
                    Ok(deadline) => deadline,
                    Err(_) => break,
                };
                let wait = deadline.map(|at| at.saturating_duration_since(Instant::now()));
                match (wake.as_ref(), wait) {
                    (Some(wake), Some(wait)) => {
                        let timer = cx.background_executor().timer(wait);
                        tokio::select! {
                            _ = wake.notified() => {},
                            _ = task_wake.notified() => {},
                            _ = timer => {},
                        }
                    }
                    (Some(wake), None) => {
                        tokio::select! {
                            _ = wake.notified() => {},
                            _ = task_wake.notified() => {},
                        }
                    }
                    (None, Some(wait)) => {
                        let timer = cx.background_executor().timer(wait);
                        tokio::select! {
                            _ = task_wake.notified() => {},
                            _ = timer => {},
                        }
                    }
                    (None, None) => task_wake.notified().await,
                }
            }
        });
        let font = crate::element::terminal_font(&settings);
        let session = TerminalSession::new(stream, &settings);
        session.focus(false);
        Self {
            session,
            settings,
            colors,
            font,
            contrast_cache: HashMap::new(),
            focus,
            find: FindState::default(),
            copy_mode: None,
            input: InputBuffer::default(),
            bounds: Bounds::default(),
            cell: gpui::size(px(8.), px(16.)),
            input_origin: Point::default(),
            input_layout: None,
            focused: false,
            blink_on: true,
            blink_at: Instant::now(),
            copied_until: None,
            notice: None,
            core_client: None,
            hover_points: BTreeSet::new(),
            hover_target: None,
            hover_point: None,
            find_visible: BTreeMap::new(),
            find_visible_key: None,
            find_refresh_pending: false,
            find_refresh_at: Instant::now(),
            frame_cache: None,
            frame_dirty: true,
            cwd: PathBuf::new(),
            home: std::env::var_os("HOME").map(PathBuf::from),
            dragging: false,
            observing: false,
            scroll_remainder: 0.,
            prefix: Keystroke::parse("ctrl-b").ok(),
            prefix_pending: false,
            last_display: None,
            wake_local,
            _timer: timer,
            _subscriptions: subscriptions,
        }
    }
    /// The embedding workspace can install its configured prefix, or disable it
    /// and call `enter_copy_mode` after handling Prefix+[ itself.
    pub fn set_prefix(&mut self, prefix: Option<Keystroke>) {
        self.prefix = prefix;
        self.prefix_pending = false;
    }
    pub fn set_directory(&mut self, cwd: impl Into<PathBuf>, home: Option<PathBuf>) {
        self.cwd = cwd.into();
        self.home = home;
        self.hover_point = None;
    }
    /// Installs the core connection used for actions such as `terminal.put` image paste.
    pub fn set_core_client(&mut self, client: Arc<CoreClient>) {
        self.core_client = Some(client);
    }
    pub fn is_closed(&self) -> bool {
        self.session.closed
    }
    pub fn size_control(&self) -> SizeControl {
        self.session.size_control
    }
    pub fn is_observing(&self) -> bool {
        self.observing
    }
    pub fn set_observing(&mut self, observing: bool, cx: &mut Context<Self>) {
        self.observing = observing;
        if observing {
            self.prefix_pending = false;
        }
        cx.notify();
    }
    pub fn write_raw(&mut self, bytes: &[u8]) {
        if !self.observing {
            self.send(bytes);
        }
    }
    pub fn terminal(&self) -> &alacritty_terminal::Term<crate::session::EventProxy> {
        &self.session.term
    }
    pub fn find_state(&self) -> &FindState {
        &self.find
    }
    pub fn copy_state(&self) -> Option<&CopyMode> {
        self.copy_mode.as_ref()
    }
    pub fn marked_text(&self) -> Option<&str> {
        self.input
            .marked
            .as_ref()
            .map(|r| &self.input.text[r.clone()])
    }
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }
    pub(crate) fn redraw(&mut self, cx: &mut Context<Self>) {
        self.frame_dirty = true;
        cx.notify();
    }
    pub fn set_settings(
        &mut self,
        settings: Settings,
        colors: TerminalColors,
        cx: &mut Context<Self>,
    ) {
        self.session.apply_settings(&settings);
        self.font = crate::element::terminal_font(&settings);
        self.settings = settings;
        self.colors = colors;
        self.contrast_cache.clear();
        self.last_display = None;
        self.frame_dirty = true;
        self.reset_blink();
        cx.notify();
    }
    pub fn feed(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.session.feed(bytes);
        self.after_output(cx);
        self.redraw(cx);
    }
    /// Polls stream data, advances blink/notice timers, and returns the next
    /// local deadline so the wake task can sleep until something can change.
    fn tick(&mut self, cx: &mut Context<Self>) -> Option<Instant> {
        let was_closed = self.session.closed;
        if self.session.poll() {
            self.after_output(cx);
            self.redraw(cx);
        }
        if !was_closed && self.session.closed {
            cx.emit(TerminalEvent::Closed);
        }
        let now = Instant::now();
        if self.find.open
            && self.find_refresh_pending
            && now.duration_since(self.find_refresh_at) >= FIND_REFRESH_INTERVAL
        {
            self.refresh_find(false);
            self.find_refresh_pending = false;
            self.find_refresh_at = now;
            self.redraw(cx);
        }
        let mut deadline: Option<Instant> = None;
        if self.focused && self.copy_mode.is_none() && self.session.term.cursor_style().blinking {
            let next = self.blink_at + Duration::from_millis(600);
            if now >= next {
                self.blink_on = !self.blink_on;
                self.blink_at = now;
                deadline = Some(now + Duration::from_millis(600));
                cx.notify();
            } else {
                deadline = Some(next);
            }
        }
        if let Some(until) = self.copied_until {
            if now >= until {
                self.copied_until = None;
                self.frame_dirty = true;
                cx.notify();
            } else {
                deadline = Some(deadline.map_or(until, |d| d.min(until)));
            }
        }
        if let Some(notice) = &self.notice {
            if now >= notice.until {
                self.notice = None;
                cx.notify();
            } else {
                deadline = Some(deadline.map_or(notice.until, |d| d.min(notice.until)));
            }
        }
        if self.find.open && self.find_refresh_pending {
            let next = self.find_refresh_at + FIND_REFRESH_INTERVAL;
            deadline = Some(deadline.map_or(next, |d| d.min(next)));
        }
        deadline
    }
    fn after_output(&mut self, cx: &mut Context<Self>) {
        for event in self.session.take_events() {
            match event {
                Event::PtyWrite(text) => {
                    self.session.automatic(text.as_bytes());
                }
                Event::ColorRequest(index, format) => {
                    if index < alacritty_terminal::term::color::COUNT {
                        let color = if index < 256 {
                            self.colors.resolve(
                                AnsiColor::Indexed(index as u8),
                                self.session.term.colors(),
                            )
                        } else {
                            let n = match index {
                                257 => NamedColor::Background,
                                258 => NamedColor::Cursor,
                                _ => NamedColor::Foreground,
                            };
                            self.colors.default_color(n, self.session.term.colors())
                        };
                        self.session.automatic(
                            format(Rgb {
                                r: color.r,
                                g: color.g,
                                b: color.b,
                            })
                            .as_bytes(),
                        );
                    }
                }
                Event::TextAreaSizeRequest(format) => {
                    self.session.automatic(
                        format(WindowSize {
                            num_lines: self.session.term.screen_lines() as u16,
                            num_cols: self.session.term.columns() as u16,
                            cell_width: f32::from(self.cell.width).round() as u16,
                            cell_height: f32::from(self.cell.height).round() as u16,
                        })
                        .as_bytes(),
                    );
                }
                Event::Title(title) => cx.emit(TerminalEvent::Title(title)),
                Event::ResetTitle => cx.emit(TerminalEvent::Title(String::new())),
                Event::Bell => cx.emit(TerminalEvent::Bell),
                Event::ClipboardStore(_, text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text))
                }
                // Remote clipboard reads require a separate user gesture.
                _ => {}
            }
        }
        if self.find.open {
            self.find_refresh_pending = true;
        }
        self.hover_points.clear();
        self.hover_target = None;
        self.hover_point = None;
    }
    pub(crate) fn sync_focus(&mut self, window: &Window) {
        let focused = self.focus.is_focused(window) && window.is_window_active();
        if focused != self.focused {
            self.focused = focused;
            self.frame_dirty = true;
            self.session.term.is_focused = focused;
            self.session.focus(focused);
            if !focused {
                self.prefix_pending = false;
            }
            self.reset_blink();
        }
    }
    pub(crate) fn reset_blink(&mut self) {
        self.blink_on = true;
        self.blink_at = Instant::now();
        self.wake_local.notify_one();
    }
    pub(crate) fn configure(
        &mut self,
        bounds: Bounds<Pixels>,
        cell: gpui::Size<Pixels>,
        window: &Window,
    ) {
        let resized = self.bounds != bounds || self.cell != cell;
        self.bounds = bounds;
        self.cell = cell;
        if resized {
            self.frame_dirty = true;
        }
        self.sync_focus(window);
        let cols = (bounds.size.width / cell.width)
            .floor()
            .clamp(2., u16::MAX as f32) as u16;
        let rows = (bounds.size.height / cell.height)
            .floor()
            .clamp(1., u16::MAX as f32) as u16;
        let before = (
            self.session.term.columns(),
            self.session.term.screen_lines(),
        );
        self.session.fit(GridSize::new(cols, rows));
        if before
            != (
                self.session.term.columns(),
                self.session.term.screen_lines(),
            )
        {
            self.frame_dirty = true;
        }
        let dynamic = self.session.term.colors();
        let fg = self.colors.default_color(NamedColor::Foreground, dynamic);
        let bg = self.colors.default_color(NamedColor::Background, dynamic);
        let cursor = self.colors.default_color(NamedColor::Cursor, dynamic);
        let cell_px = [
            (f32::from(cell.width) * window.scale_factor())
                .round()
                .max(1.) as u32,
            (f32::from(cell.height) * window.scale_factor())
                .round()
                .max(1.) as u32,
        ];
        let key = (fg, bg, cursor, cell_px);
        if self.last_display != Some(key) {
            let display = Display {
                fg: Some(fg.to_css()),
                bg: Some(bg.to_css()),
                cursor: Some(cursor.to_css()),
                cell: Some(cell_px),
            };
            self.session.display(&display);
            self.last_display = Some(key);
        }
    }
    pub(crate) fn send(&mut self, bytes: &[u8]) {
        if self.observing {
            return;
        }
        self.session.write(bytes);
        self.session.term.scroll_display(Scroll::Bottom);
        self.session.term.selection = None;
        self.reset_blink();
    }
    /// Sends terminal input and reports whether local view state changed.
    fn send_input(&mut self, bytes: &[u8]) -> bool {
        let offset = self.session.term.grid().display_offset();
        let selection = self.session.term.selection.is_some();
        let blink_was_on = self.blink_on;
        self.send(bytes);
        !blink_was_on || selection || offset != self.session.term.grid().display_offset()
    }
    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.find.open || self.copy_mode.as_ref().is_some_and(|s| s.editing_search) {
            self.input
                .replace(None, &text.replace(['\r', '\n'], " "), false, None);
            self.local_input_changed();
        } else if self.copy_mode.is_none() {
            if self.observing {
                self.show_notice(
                    "Read-only observer mode — switch to interactive to paste.".into(),
                    NoticeKind::Error,
                    cx,
                );
                return;
            }
            self.send(&encode_paste(
                text,
                self.session.term.mode().contains(TermMode::BRACKETED_PASTE),
            ));
        }
        self.redraw(cx);
    }
    pub(crate) fn paste_item(&mut self, item: ClipboardItem, cx: &mut Context<Self>) {
        if self.find.open || self.copy_mode.is_some() {
            if let Some(text) = item.text() {
                self.paste_text(&text, cx);
            }
            return;
        }
        if self.observing {
            self.show_notice(
                "Read-only observer mode — switch to interactive to paste.".into(),
                NoticeKind::Error,
                cx,
            );
            return;
        }
        if let Some(text) = item.text()
            && !text.is_empty()
        {
            self.paste_text(&text, cx);
            return;
        }
        let Some(image) = item.entries.iter().find_map(|entry| match entry {
            ClipboardEntry::Image(image) => Some(image.clone()),
            _ => None,
        }) else {
            return;
        };
        self.paste_image(image.bytes, image.format.extension(), cx);
    }
    fn handle_external_drop(
        &mut self,
        paths: &ExternalPaths,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.observing {
            self.show_notice(
                "Read-only observer mode — switch to interactive to drop files.".into(),
                NoticeKind::Error,
                cx,
            );
            return;
        }
        let paths = paths.paths().to_vec();
        if paths.is_empty() {
            return;
        }
        let Some(client) = self.core_client.clone() else {
            self.show_notice(
                "File drop upload is unavailable in this view.".into(),
                NoticeKind::Error,
                cx,
            );
            return;
        };
        let Some(terminal) = self.session.terminal().map(str::to_owned) else {
            self.show_notice(
                "File drop upload is unavailable until the terminal is attached.".into(),
                NoticeKind::Error,
                cx,
            );
            return;
        };
        self.show_notice("Uploading file(s)…".into(), NoticeKind::Busy, cx);
        let bg = cx.background_executor().clone();
        cx.spawn(async move |weak, cx| {
            let loaded = bg
                .spawn(async move {
                    let mut items = Vec::with_capacity(paths.len());
                    for path in paths {
                        items.push(validate_and_read_drop_file(&path)?);
                    }
                    Ok::<_, String>(items)
                })
                .await;
            let files = match loaded {
                Ok(files) => files,
                Err(msg) => {
                    let _ = weak.update(cx, |view, cx| {
                        view.show_notice(msg, NoticeKind::Error, cx);
                    });
                    return;
                }
            };
            let mut quoted_paths = Vec::with_capacity(files.len());
            for (name, bytes) in files {
                match client.terminal_put(&terminal, &name, &bytes).await {
                    Ok(put) => quoted_paths.push(quote_path(&put.path)),
                    Err(err) => {
                        let _ = weak.update(cx, |view, cx| {
                            view.show_notice(paste_error(&err), NoticeKind::Error, cx);
                        });
                        return;
                    }
                }
            }
            let joined = quoted_paths.join(" ");
            let _ = weak.update(cx, |view, cx| {
                view.notice = None;
                view.paste_text(&joined, cx);
            });
        })
        .detach();
    }
    fn paste_image(&mut self, bytes: Vec<u8>, extension: &'static str, cx: &mut Context<Self>) {
        let Some(client) = self.core_client.clone() else {
            self.show_notice(
                "Image paste is unavailable in this view.".into(),
                NoticeKind::Error,
                cx,
            );
            return;
        };
        let Some(terminal) = self.session.terminal().map(str::to_owned) else {
            self.show_notice(
                "Image paste is unavailable until the terminal is attached.".into(),
                NoticeKind::Error,
                cx,
            );
            return;
        };
        let name = format!("pasted-image.{extension}");
        self.show_notice("Pasting image…".into(), NoticeKind::Busy, cx);
        cx.spawn(async move |weak, cx| {
            let result = client.terminal_put(&terminal, &name, &bytes).await;
            let _ = weak.update(cx, |view, cx| match result {
                Ok(put) => {
                    view.notice = None;
                    let path = quote_path(&put.path);
                    view.paste_text(&path, cx);
                }
                Err(err) => view.show_notice(paste_error(&err), NoticeKind::Error, cx),
            });
        })
        .detach();
    }
    pub(crate) fn show_notice(&mut self, text: String, kind: NoticeKind, cx: &mut Context<Self>) {
        let duration = match kind {
            NoticeKind::Busy => Duration::from_secs(15),
            NoticeKind::Error => Duration::from_secs(5),
        };
        self.notice = Some(Notice {
            text,
            kind,
            until: Instant::now() + duration,
        });
        self.wake_local.notify_one();
        cx.notify();
    }
    pub fn open_find(&mut self, cx: &mut Context<Self>) {
        self.copy_mode = None;
        self.wake_local.notify_one();
        self.prefix_pending = false;
        self.find.open = true;
        self.input.set(self.find.query.clone(), true);
        self.refresh_find(true);
        self.find_refresh_pending = false;
        self.find_refresh_at = Instant::now();
        self.redraw(cx);
    }
    pub fn close_find(&mut self, cx: &mut Context<Self>) {
        self.find.close();
        self.find_refresh_pending = false;
        self.input = InputBuffer::default();
        self.wake_local.notify_one();
        self.redraw(cx);
    }
    pub fn find_step(&mut self, newer: bool, cx: &mut Context<Self>) {
        self.find.step(newer);
        self.reveal_match();
        self.redraw(cx);
    }
    fn refresh_find(&mut self, reveal: bool) {
        self.find.search(
            TextSnapshot::capture(&self.session.term),
            self.find.query.clone(),
        );
        if reveal {
            self.reveal_match();
        }
    }
    fn reveal_match(&mut self) {
        if let Some(m) = self.find.selected.and_then(|i| self.find.matches.get(i))
            && let Some(point) = self.find.snapshot.lines[m.line].points.get(m.chars.start)
        {
            let target = (-point.line.0).max(0) as usize;
            let delta = target as i32 - self.session.term.grid().display_offset() as i32;
            self.session.term.scroll_display(Scroll::Delta(delta));
        }
    }
    pub(crate) fn local_input_changed(&mut self) {
        if self.find.open {
            self.find.search(
                TextSnapshot::capture(&self.session.term),
                self.input.text.clone(),
            );
            self.find_refresh_pending = false;
            self.find_refresh_at = Instant::now();
            self.reveal_match();
        } else if let Some(mode) = &mut self.copy_mode {
            mode.query = self.input.text.clone();
        }
    }
    pub fn enter_copy_mode(&mut self, cx: &mut Context<Self>) {
        self.find.close();
        self.input = InputBuffer::default();
        self.copy_mode = Some(CopyMode::new(
            &TextSnapshot::capture(&self.session.term).plain_text(),
        ));
        self.prefix_pending = false;
        self.redraw(cx);
    }
    fn copy(&mut self, cx: &mut Context<Self>) {
        let text = if let Some(mode) = &self.copy_mode {
            Some(mode.selected_text())
        } else if self.find.open {
            Some(self.input.text[self.input.selection.clone()].into())
        } else {
            self.session.term.selection_to_string()
        };
        if let Some(text) = text
            && !text.is_empty()
        {
            self.copy_text(text, cx);
        }
    }
    fn copy_text(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.copied_until = Some(Instant::now() + Duration::from_millis(1500));
        self.wake_local.notify_one();
        cx.emit(TerminalEvent::Copied(text));
        self.redraw(cx);
    }
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let m = key.modifiers;
        let name = key.key.as_str();
        // IME owns all keys until its marked text has committed or been cancelled.
        if self.input.marked.is_some() {
            return;
        }
        let command = if cfg!(target_os = "macos") {
            m.platform
        } else {
            m.control && m.shift
        };
        let mut handled = true;
        let mut local_change = false;
        let mut redraw = false;
        if command && name == "f" {
            local_change = true;
            redraw = true;
            self.open_find(cx);
        } else if command && name == "c" {
            redraw = true;
            self.copy(cx);
        } else if command && name == "v" {
            local_change = true;
            redraw = true;
            if let Some(item) = cx.read_from_clipboard() {
                self.paste_item(item, cx);
            }
        } else if self.find.open || self.copy_mode.as_ref().is_some_and(|s| s.editing_search) {
            local_change = true;
            redraw = true;
            match name {
                "escape" | "esc" => {
                    if self.find.open {
                        self.close_find(cx);
                    } else {
                        self.copy_mode.as_mut().unwrap().editing_search = false;
                        self.input = InputBuffer::default();
                    }
                }
                "enter" => {
                    if self.find.open {
                        self.find_step(m.shift, cx);
                    } else {
                        let mode = self.copy_mode.as_mut().unwrap();
                        mode.editing_search = false;
                        mode.search(mode.reverse);
                        self.input = InputBuffer::default();
                    }
                }
                "backspace" => {
                    self.input.backspace();
                    self.local_input_changed();
                }
                "a" if command => self.input.selection = 0..self.input.text.len(),
                "left" | "right" | "home" | "end" => self.move_input_cursor(name, m.shift),
                _ => handled = false,
            }
        } else if self.copy_mode.is_some() {
            local_change = true;
            redraw = true;
            let logical = if m.control {
                format!("ctrl-{name}")
            } else if m.shift && name.len() == 1 {
                name.to_uppercase()
            } else {
                name.into()
            };
            let mode = self.copy_mode.as_mut().unwrap();
            let outcome = mode.key(&logical);
            if mode.editing_search {
                self.input.set(mode.query.clone(), true);
            }
            if outcome.copy {
                self.copy(cx);
            }
            if outcome.exit {
                self.copy_mode = None;
                self.wake_local.notify_one();
            }
        } else if self.observing {
            redraw = true;
            if !m.platform && !m.control {
                self.show_notice(
                    "Read-only observer mode — switch to interactive to type.".into(),
                    NoticeKind::Error,
                    cx,
                );
            } else {
                handled = false;
            }
        } else if self.prefix_pending {
            self.prefix_pending = false;
            if name == "[" && !m.control && !m.platform {
                redraw = true;
                self.enter_copy_mode(cx);
            } else {
                if let Some(prefix) = &self.prefix
                    && let Some(bytes) = encode_key(
                        prefix,
                        *self.session.term.mode(),
                        cfg!(target_os = "macos"),
                        self.settings.option_as_alt,
                    )
                {
                    redraw |= self.send_input(&bytes);
                }
                if self
                    .prefix
                    .as_ref()
                    .is_none_or(|p| p.key != key.key || p.modifiers != key.modifiers)
                {
                    if let Some(bytes) = encode_key(
                        key,
                        *self.session.term.mode(),
                        cfg!(target_os = "macos"),
                        self.settings.option_as_alt,
                    ) {
                        redraw |= self.send_input(&bytes);
                    } else {
                        handled = false;
                    }
                }
            }
        } else if self
            .prefix
            .as_ref()
            .is_some_and(|p| p.key == key.key && p.modifiers == key.modifiers)
        {
            self.prefix_pending = true;
            redraw = true;
        } else if let Some(bytes) = encode_key(
            key,
            *self.session.term.mode(),
            cfg!(target_os = "macos"),
            self.settings.option_as_alt,
        ) {
            // Sending input changes no local cell; the echoed output repaints.
            // Only redraw for local side effects like blink or scroll reset.
            redraw |= self.send_input(&bytes);
        } else {
            handled = false;
        }
        if handled {
            cx.stop_propagation();
            window.prevent_default();
            if local_change {
                window.notify_text_input_changed(&self.focus);
            }
            if redraw {
                self.redraw(cx);
            }
        }
    }
    fn move_input_cursor(&mut self, key: &str, shift: bool) {
        self.input.move_cursor(key, shift);
    }
    fn grid_point(&self, position: Point<Pixels>) -> (TermPoint, Side) {
        let x = ((position.x - self.bounds.left()) / self.cell.width).max(0.);
        let y = ((position.y - self.bounds.top()) / self.cell.height).max(0.);
        let col = (x.floor() as usize).min(self.session.term.columns() - 1);
        let row = (y.floor() as usize).min(self.session.term.screen_lines() - 1) as i32
            - self.session.term.grid().display_offset() as i32;
        (
            TermPoint::new(Line(row), Column(col)),
            if x.fract() < 0.5 {
                Side::Left
            } else {
                Side::Right
            },
        )
    }
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if self.copy_mode.is_some() {
            return;
        }
        if event.modifiers.platform {
            self.update_hover(event.position);
            if let Some(target) = self.hover_target.clone() {
                match &target {
                    LinkTarget::Url(url) => cx.open_url(url),
                    LinkTarget::Path { path, .. } => cx.open_with_system(path),
                }
                cx.emit(TerminalEvent::OpenLink(target));
                cx.stop_propagation();
                return;
            }
        }
        if self.find.open {
            self.close_find(cx);
        }
        let (point, side) = self.grid_point(event.position);
        let kind = match event.click_count {
            2 => SelectionType::Semantic,
            3.. => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        if event.modifiers.shift
            && let Some(selection) = &mut self.session.term.selection
        {
            selection.update(point, side);
        } else {
            self.session.term.selection = Some(Selection::new(kind, point, side));
        }
        self.dragging = true;
        cx.stop_propagation();
        self.redraw(cx);
    }
    fn mouse_move(&mut self, event: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.copy_mode.is_some() {
            return;
        }
        if self.dragging {
            if event.position.y < self.bounds.top() {
                self.session.term.scroll_display(Scroll::Delta(1));
            } else if event.position.y > self.bounds.bottom() {
                self.session.term.scroll_display(Scroll::Delta(-1));
            }
            let (point, side) = self.grid_point(event.position);
            if let Some(selection) = &mut self.session.term.selection {
                selection.update(point, side);
            }
            self.redraw(cx);
        } else {
            let old = self.hover_target.clone();
            if self.bounds.contains(&event.position) {
                self.update_hover(event.position);
            } else {
                self.hover_points.clear();
                self.hover_target = None;
                self.hover_point = None;
            }
            if old != self.hover_target {
                self.redraw(cx);
            }
        }
    }
    pub(crate) fn mouse_move_outside(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.bounds.contains(&event.position) {
            if self.dragging {
                self.mouse_move(event, window, cx);
            } else {
                self.hover_point = None;
                if self.hover_target.take().is_some() {
                    self.hover_points.clear();
                    self.redraw(cx);
                }
            }
        }
    }
    fn mouse_up(&mut self, _event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.dragging {
            self.dragging = false;
            if self.settings.copy_on_select {
                self.copy(cx);
            }
            self.redraw(cx);
        }
    }
    fn update_hover(&mut self, position: Point<Pixels>) {
        let (point, _) = self.grid_point(position);
        if self.hover_point == Some(point) {
            return;
        }
        self.hover_point = Some(point);
        self.hover_points.clear();
        self.hover_target = None;
        if let Some(link) = self.session.term.grid()[point].hyperlink() {
            for indexed in self.session.term.grid().display_iter() {
                if indexed.cell.hyperlink().as_ref() == Some(&link) {
                    self.hover_points.insert(indexed.point);
                }
            }
            self.hover_target = Some(LinkTarget::Url(link.uri().into()));
            return;
        }
        let snapshot = TextSnapshot::at_point(&self.session.term, point);
        for line in &snapshot.lines {
            let Some(index) = line.points.iter().position(|p| {
                *p == point
                    || (p.line == point.line
                        && p.column.0 + 1 == point.column.0
                        && self.session.term.grid()[*p]
                            .flags
                            .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR))
            }) else {
                continue;
            };
            let byte = line
                .text
                .char_indices()
                .nth(index)
                .map_or(line.text.len(), |(i, _)| i);
            for link in detect_links(&line.text, &self.cwd, self.home.as_deref()) {
                if link.bytes.contains(&byte) {
                    let start = line.text[..link.bytes.start].chars().count();
                    let end = start + line.text[link.bytes.clone()].chars().count();
                    self.hover_points
                        .extend(line.points[start..end].iter().copied());
                    self.hover_target = Some(link.target);
                    return;
                }
            }
        }
    }
    fn scroll(&mut self, event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let delta = match event.delta {
            ScrollDelta::Pixels(p) => {
                let v = if p.y == px(0.) { p.x } else { p.y };
                v / self.cell.height
            }
            ScrollDelta::Lines(p) => {
                if p.y == 0. {
                    p.x
                } else {
                    p.y
                }
            }
        };
        if !delta.is_finite() {
            return;
        }
        self.scroll_remainder += delta;
        let rows = self.scroll_remainder.trunc().clamp(-1000., 1000.) as i32;
        self.scroll_remainder -= rows as f32;
        if rows == 0 {
            return;
        }
        if let Some(mode) = &mut self.copy_mode {
            mode.row = (mode.row as i32 - rows).clamp(0, mode.lines.len() as i32 - 1) as usize;
        } else if !self.observing
            && self.session.term.mode().intersects(TermMode::MOUSE_MODE)
            && !event.modifiers.shift
            && !self.find.open
            && !self.dragging
        {
            let (point, _) = self.grid_point(event.position);
            let row =
                (point.line.0 + self.session.term.grid().display_offset() as i32).max(0) as usize;
            let bytes = encode_wheel(
                rows > 0,
                point.column.0,
                row,
                event.modifiers,
                *self.session.term.mode(),
            );
            self.session
                .write(&bytes.repeat(rows.unsigned_abs() as usize));
        } else if !self.observing
            && self
                .session
                .term
                .mode()
                .contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
            && !event.modifiers.shift
            && !self.find.open
        {
            let key = Keystroke::parse(if rows > 0 { "up" } else { "down" }).unwrap();
            if let Some(bytes) = encode_key(&key, *self.session.term.mode(), false, false) {
                self.send(&bytes.repeat(rows.unsigned_abs() as usize));
            }
        } else {
            self.session.term.scroll_display(Scroll::Delta(rows));
        }
        cx.stop_propagation();
        self.redraw(cx);
    }
}
impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .key_context("Terminal")
            .track_focus(&self.focus)
            .cursor(if self.hover_target.is_some() {
                gpui::CursorStyle::PointingHand
            } else {
                gpui::CursorStyle::IBeam
            })
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll))
            .on_drop(cx.listener(Self::handle_external_drop))
            .child(TerminalElement::new(cx.entity()))
            .when(self.find.open, |root| root.child(self.find_bar(cx)))
            .when_some(self.notice.clone(), |root, notice| {
                root.child(self.notice_bar(notice))
            })
    }
}
impl TerminalView {
    fn notice_bar(&self, notice: Notice) -> impl IntoElement {
        let theme = &self.colors.theme;
        let color = match notice.kind {
            NoticeKind::Error => theme.danger,
            NoticeKind::Busy => theme.text,
        };
        let enter_id = SharedString::from(format!("terminal-notice-{}", notice.text));
        let mut pill = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .py(px(5.))
            .rounded(px(6.))
            .bg(theme.surface.to_hsla())
            .text_color(color.to_hsla())
            .text_size(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if notice.kind == NoticeKind::Busy {
            pill = pill.child(
                herdr_design::Icon::Loader
                    .svg(color.to_hsla())
                    .size(px(13.))
                    .flex_shrink_0()
                    .with_timed_transformation(TimedTransformation::rotation(
                        Duration::from_secs(1),
                        Transformation::default(),
                    )),
            );
        }
        let pill = pill.child(notice.text).with_animation(
            enter_id,
            Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
            |el, delta| {
                if delta < 0.999 {
                    el.opacity(delta.clamp(0.0, 1.0))
                        .mb(px(-6.0 * (1.0 - delta)))
                } else {
                    el
                }
            },
        );
        div()
            .absolute()
            .bottom(px(8.))
            .left(px(8.))
            .right(px(8.))
            .flex()
            .justify_center()
            .child(pill)
    }
    fn find_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = &self.colors.theme;
        div()
            .absolute()
            .top(px(6.))
            .right(px(8.))
            .h(px(32.))
            .max_w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .rounded(px(16.))
            .bg(theme.surface.to_hsla())
            .text_color(theme.text.to_hsla())
            .text_size(px(13.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(crate::element::FindInputElement { view: cx.entity() })
            .child(self.find.count_label())
            .child(
                div()
                    .id("find-older")
                    .cursor_pointer()
                    .child("↑")
                    .on_click(cx.listener(|v, _, _, cx| v.find_step(false, cx))),
            )
            .child(
                div()
                    .id("find-newer")
                    .cursor_pointer()
                    .child("↓")
                    .on_click(cx.listener(|v, _, _, cx| v.find_step(true, cx))),
            )
            .child(
                div()
                    .id("find-close")
                    .cursor_pointer()
                    .child("×")
                    .on_click(cx.listener(|v, _, _, cx| v.close_find(cx))),
            )
            .with_animation(
                "terminal-find-bar-enter",
                Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
                |el, delta| {
                    if delta < 0.999 {
                        el.opacity(delta.clamp(0.0, 1.0))
                            .mt(px(-6.0 * (1.0 - delta)))
                    } else {
                        el
                    }
                },
            )
    }
}

const MAX_PUT_BYTES: usize = 8 * 1024 * 1024;

fn validate_and_read_drop_file(path: &Path) -> Result<(String, Vec<u8>), String> {
    let meta =
        std::fs::metadata(path).map_err(|err| format!("Cannot read {}: {err}", path.display()))?;
    if !meta.is_file() {
        return Err(format!(
            "Only regular files can be dropped ({}).",
            path.display()
        ));
    }
    if meta.len() == 0 {
        return Err(format!("Cannot upload empty file ({}).", path.display()));
    }
    if meta.len() > MAX_PUT_BYTES as u64 {
        return Err(format!(
            "File exceeds 8 MB limit for terminal.put ({}).",
            path.display()
        ));
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| format!("Invalid file name: {}", path.display()))?
        .to_owned();
    let bytes =
        std::fs::read(path).map_err(|err| format!("Failed reading {}: {err}", path.display()))?;
    if bytes.is_empty() || bytes.len() > MAX_PUT_BYTES {
        return Err(format!("File size out of bounds: {}", path.display()));
    }
    Ok((name, bytes))
}

fn quote_path(path: &str) -> String {
    if !path.is_empty()
        && path.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '_' | '-' | '.' | '/' | '@' | '%' | '+' | ',' | ':' | '=')
        })
    {
        return path.to_owned();
    }
    format!("'{}'", path.replace('\'', "'\\''"))
}

fn paste_error(err: &ClientError) -> String {
    if err.is_method_not_found() {
        return "Image paste needs a newer Herdr server. Update it in Settings.".into();
    }
    match err {
        ClientError::Disconnected => "Image paste failed: not connected to Herdr.".into(),
        ClientError::Rpc(rpc) => match rpc.kind() {
            Some("finished") => "Image paste failed: the terminal has finished.".into(),
            Some("not_found") => "Image paste failed: the terminal no longer exists.".into(),
            Some("unavailable") | Some("machine_unknown") => {
                "Image paste failed: the machine is unavailable.".into()
            }
            Some("invalid_params") => "Image paste failed: the server rejected the image.".into(),
            _ => format!("Image paste failed: {}", rpc.message),
        },
        _ => format!("Image paste failed: {err}"),
    }
}

#[cfg(test)]
mod paste_tests {
    use super::*;
    use gpui::ImageFormat;

    #[test]
    fn images_and_extensions_are_selected_without_touching_text() {
        let image = gpui::Image {
            format: ImageFormat::Png,
            bytes: vec![1, 2, 3],
            id: 7,
        };
        let item = ClipboardItem::new_image(&image);
        assert!(item.text().is_none());
        assert!(matches!(item.entries[0], ClipboardEntry::Image(_)));
        assert_eq!(ImageFormat::Png.extension(), "png");
        assert_eq!(ImageFormat::Webp.extension(), "webp");
    }

    #[test]
    fn paths_are_only_quoted_when_needed() {
        assert_eq!(
            quote_path("/tmp/herdr/t1/pasted-image.png"),
            "/tmp/herdr/t1/pasted-image.png"
        );
        assert_eq!(quote_path("/tmp/my image.png"), "'/tmp/my image.png'");
        assert_eq!(quote_path("/tmp/it's.png"), "'/tmp/it'\\''s.png'");
    }

    #[test]
    fn older_servers_get_an_update_hint() {
        let err = ClientError::Rpc(herdr_core_client::RpcError {
            code: -32601,
            message: "method not found".into(),
            data: None,
        });
        assert!(paste_error(&err).contains("newer Herdr"));
    }

    #[test]
    fn drop_file_validation_enforces_regular_nonempty_and_8mb_limit() {
        let dir = std::env::temp_dir().join(format!("herdr-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(validate_and_read_drop_file(&dir).is_err());

        let empty = dir.join("empty.txt");
        std::fs::write(&empty, b"").unwrap();
        assert!(validate_and_read_drop_file(&empty).is_err());

        let valid = dir.join("hello.txt");
        std::fs::write(&valid, b"world").unwrap();
        let (name, bytes) = validate_and_read_drop_file(&valid).unwrap();
        assert_eq!(name, "hello.txt");
        assert_eq!(bytes, b"world");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
