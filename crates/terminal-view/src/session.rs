use alacritty_terminal::{
    event::{Event, EventListener},
    grid::Dimensions,
    term::{Config, Term},
    vte::ansi::{CursorShape, CursorStyle, Processor},
};
use herdr_core_client::{AttachEvent, AttachStream, Display, SizeControl};
use herdr_prefs::Settings;
use std::{sync::mpsc, time::Instant};

#[derive(Clone)]
pub struct EventProxy(mpsc::Sender<Event>);
impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        let _ = self.0.send(event);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
}
impl Dimensions for GridSize {
    fn columns(&self) -> usize {
        self.cols as usize
    }
    fn screen_lines(&self) -> usize {
        self.rows as usize
    }
    fn total_lines(&self) -> usize {
        self.rows as usize
    }
}
impl GridSize {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            cols: cols.max(2),
            rows: rows.max(1),
        }
    }
}

pub struct TerminalSession {
    pub term: Term<EventProxy>,
    processor: Processor,
    events: mpsc::Receiver<Event>,
    stream: Option<AttachStream>,
    pub size_control: SizeControl,
    desired: GridSize,
    last_resize: Option<GridSize>,
    pub closed: bool,
}
impl TerminalSession {
    pub fn new(stream: Option<AttachStream>, settings: &Settings) -> Self {
        let control = stream
            .as_ref()
            .map(AttachStream::size_control)
            .unwrap_or(SizeControl {
                cols: 80,
                rows: 24,
                leads: true,
            });
        let size = GridSize::new(control.cols, control.rows);
        let (tx, events) = mpsc::channel();
        Self {
            term: Term::new(config(settings), &size, EventProxy(tx)),
            processor: Processor::new(),
            events,
            stream,
            size_control: control,
            desired: size,
            last_resize: None,
            closed: false,
        }
    }
    pub fn terminal(&self) -> Option<&str> {
        self.stream.as_ref().map(AttachStream::terminal)
    }
    /// Processes bounded batches on the UI thread. CREDIT is returned even for
    /// batches below the protocol threshold, so an idle stream never holds it.
    pub fn poll(&mut self) -> bool {
        if self.closed {
            return false;
        }
        let mut changed = false;
        let mut bytes = 0;
        while bytes < 1024 * 1024 {
            let event = match self.stream.as_mut().map(AttachStream::try_recv) {
                Some(Ok(event)) => event,
                Some(Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)) => {
                    if !self.closed {
                        self.closed = true;
                        changed = true;
                    }
                    break;
                }
                _ => break,
            };
            changed = true;
            match event {
                AttachEvent::Data(data) => {
                    bytes += data.len();
                    self.feed(&data);
                }
                AttachEvent::SizeControl(control) => self.apply_size_control(control),
                AttachEvent::Closed(_) => {
                    self.closed = true;
                    break;
                }
            }
        }
        if let Some(stream) = &mut self.stream {
            stream.flush_credit();
        }
        changed |= self.expire_sync(Instant::now());
        changed
    }
    fn expire_sync(&mut self, now: Instant) -> bool {
        if self
            .processor
            .sync_timeout()
            .sync_timeout()
            .is_some_and(|deadline| now >= deadline)
        {
            self.processor.stop_sync(&mut self.term);
            true
        } else {
            false
        }
    }
    pub fn feed(&mut self, bytes: &[u8]) {
        self.processor.advance(&mut self.term, bytes);
    }
    pub fn take_events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
    pub fn apply_settings(&mut self, settings: &Settings) {
        self.term.set_options(config(settings));
    }
    pub fn apply_size_control(&mut self, control: SizeControl) {
        let gained = control.leads && !self.size_control.leads;
        self.size_control = control;
        if control.cols > 0 && control.rows > 0 {
            self.term.resize(GridSize::new(control.cols, control.rows));
        }
        if gained {
            self.last_resize = None;
        }
        self.send_resize();
    }
    pub fn fit(&mut self, size: GridSize) {
        self.desired = size;
        if self.stream.is_none() {
            self.term.resize(size);
        }
        self.send_resize();
    }
    fn send_resize(&mut self) {
        if !self.closed
            && self.size_control.leads
            && self.last_resize != Some(self.desired)
            && let Some(stream) = &self.stream
            && stream.resize(self.desired.cols, self.desired.rows)
        {
            self.last_resize = Some(self.desired);
            if !stream.server_size_control() {
                self.term.resize(self.desired);
            }
        }
    }
    pub fn write(&self, bytes: &[u8]) -> bool {
        !self.closed && self.stream.as_ref().is_some_and(|s| s.write_input(bytes))
    }
    pub fn automatic(&self, bytes: &[u8]) -> bool {
        !self.closed
            && self
                .stream
                .as_ref()
                .is_some_and(|s| s.write_automatic(bytes))
    }
    pub fn focus(&self, focused: bool) {
        if let Some(s) = &self.stream {
            s.set_focus(focused);
        }
    }
    pub fn display(&self, display: &Display) {
        if let Some(s) = &self.stream {
            s.set_display(display);
        }
    }
}
fn config(settings: &Settings) -> Config {
    Config {
        default_cursor_style: CursorStyle {
            shape: match settings.cursor.as_str() {
                "bar" => CursorShape::Beam,
                "underline" => CursorShape::Underline,
                _ => CursorShape::Block,
            },
            blinking: settings.cursor_blink,
        },
        ..Config::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::TextSnapshot;
    use alacritty_terminal::{
        index::{Column, Line, Point},
        term::cell::Flags,
    };
    #[test]
    fn processor_handles_split_utf8_cjk_osc_and_protocol_replies() {
        let mut s = TerminalSession::new(None, &Settings::default());
        let data = "\x1b[1;3;4;9m中😀\x1b[0m\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\";
        for b in data.as_bytes() {
            s.feed(&[*b]);
        }
        let cell = &s.term.grid()[Point::new(Line(0), Column(0))];
        assert!(cell.flags.contains(
            Flags::BOLD | Flags::ITALIC | Flags::UNDERLINE | Flags::STRIKEOUT | Flags::WIDE_CHAR
        ));
        assert!(
            TextSnapshot::capture(&s.term)
                .plain_text()
                .starts_with("中😀link")
        );
        assert_eq!(
            s.term.grid()[Point::new(Line(0), Column(4))]
                .hyperlink()
                .unwrap()
                .uri(),
            "https://example.com"
        );
        s.feed(b"\x1b[6n");
        assert!(
            s.take_events()
                .iter()
                .any(|e| matches!(e, Event::PtyWrite(_)))
        );
    }
    #[test]
    fn follower_uses_authoritative_size_and_search_joins_soft_wraps() {
        let mut s = TerminalSession::new(None, &Settings::default());
        s.apply_size_control(SizeControl {
            cols: 5,
            rows: 2,
            leads: false,
        });
        s.feed(b"abcdefgh");
        assert_eq!(s.term.columns(), 5);
        assert!(
            TextSnapshot::capture(&s.term)
                .plain_text()
                .starts_with("abcdefgh")
        );
    }
    #[test]
    fn synchronized_output_timeout_flushes_buffer_without_more_data() {
        let mut session = TerminalSession::new(None, &Settings::default());
        session.feed(b"\x1b[?2026hbuffered");
        assert!(
            !TextSnapshot::capture(&session.term)
                .plain_text()
                .contains("buffered")
        );
        let deadline = session.processor.sync_timeout().sync_timeout().unwrap();
        assert!(session.expire_sync(deadline));
        assert!(
            TextSnapshot::capture(&session.term)
                .plain_text()
                .contains("buffered")
        );
        assert!(!session.expire_sync(deadline));
    }
    #[test]
    fn local_selection_and_copy_snapshot_survive_application_mouse_mode() {
        use crate::{copy_mode::CopyMode, find::find_matches};
        use alacritty_terminal::{
            index::Side,
            selection::{Selection, SelectionType},
        };
        let mut session = TerminalSession::new(None, &Settings::default());
        session.feed("中😀 hello\r\nsecond".as_bytes());
        let snapshot = TextSnapshot::capture(&session.term);
        let copy = CopyMode::new(&snapshot.plain_text());
        session.feed(b"\x1b[?1000h\x1b[?1006h");
        let mut selection = Selection::new(
            SelectionType::Simple,
            Point::new(Line(0), Column(0)),
            Side::Left,
        );
        selection.update(Point::new(Line(0), Column(3)), Side::Right);
        session.term.selection = Some(selection);
        assert_eq!(session.term.selection_to_string().as_deref(), Some("中😀"));
        session.feed(b" later");
        assert!(!copy.lines.join("\n").contains("later"));
        let matches = find_matches(
            &snapshot
                .lines
                .iter()
                .map(|l| l.text.clone())
                .collect::<Vec<_>>(),
            "hello",
        );
        let found = &matches[0];
        assert_eq!(
            snapshot.lines[found.line].points[found.chars.start],
            Point::new(Line(0), Column(5))
        );
        assert!(
            TextSnapshot::at_point(&session.term, Point::new(Line(0), Column(5)))
                .plain_text()
                .starts_with("中😀 hello")
        );
    }
}
