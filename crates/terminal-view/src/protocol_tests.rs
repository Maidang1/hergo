//! Integration through the public CoreClient: no test-only AttachStream constructors.
use crate::{GridSize, TerminalSession, text::TextSnapshot};
use alacritty_terminal::grid::Dimensions;
use herdr_core_client::{AttachParams, AttachStream, CoreClient, Display, Frame, FrameKind, wire};
use herdr_prefs::Settings;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

async fn attached() -> (CoreClient, AttachStream, DuplexStream) {
    let (client_io, server_io) = tokio::io::duplex(65536);
    let server = tokio::spawn(async move {
        let mut io = BufReader::new(server_io);
        let mut request = String::new();
        io.read_line(&mut request).await.unwrap();
        let id = request_id(&request);
        io.get_mut().write_all(format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"generation\":1,\"version\":\"0.1.23\",\"core\":{{\"id\":\"c1\",\"name\":\"test\"}},\"framed\":true,\"methods\":[],\"features\":[]}}}}\n").as_bytes()).await.unwrap();
        let request = wire::read_frame(&mut io).await.unwrap().unwrap();
        let id = request_id(std::str::from_utf8(&request.payload).unwrap());
        let response = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"channel\":1,\"resize_notifications\":true,\"automatic_input\":true,\"size_control\":true,\"terminal\":{{\"address\":\"t1\",\"cwd\":\"/tmp\",\"state\":\"live\",\"created_ms\":1,\"screen\":\"exact\",\"cols\":80,\"rows\":24}}}}}}"
        );
        wire::write_frame(io.get_mut(), 0, FrameKind::Data, response.as_bytes())
            .await
            .unwrap();
        io.into_inner()
    });
    let client = CoreClient::from_stream(client_io, 1).await.unwrap();
    let (_, stream) = client
        .terminal_attach(&AttachParams {
            terminal: "t1".into(),
            cols: 80,
            rows: 24,
            history: 0,
            observe: false,
            resize_notifications: true,
            size_control: true,
            resumed: false,
            display: None,
            caller: None,
        })
        .await
        .unwrap();
    (client, stream, server.await.unwrap())
}
fn request_id(text: &str) -> u64 {
    regex::Regex::new(r#""id"\s*:\s*(\d+)"#)
        .unwrap()
        .captures(text)
        .unwrap()[1]
        .parse()
        .unwrap()
}
async fn read(io: &mut DuplexStream) -> Frame {
    tokio::time::timeout(Duration::from_secs(2), wire::read_frame(io))
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}
async fn poll_until(session: &mut TerminalSession, predicate: impl Fn(&TerminalSession) -> bool) {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            session.poll();
            if predicate(session) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn attach_data_credit_resize_leadership_focus_facts_and_close() {
    let (_client, stream, mut server) = attached().await;
    let mut session = TerminalSession::new(Some(stream), &Settings::default());
    // A follower renders the core's grid, regardless of its physical viewport.
    wire::write_frame(&mut server, 1, FrameKind::SizeControl, &[80, 0, 24, 0, 0])
        .await
        .unwrap();
    poll_until(&mut session, |s| !s.size_control.leads).await;
    session.fit(GridSize::new(120, 40));
    assert_eq!(session.term.columns(), 80);
    session.focus(true);
    let frame = read(&mut server).await;
    assert_eq!(
        frame.kind,
        FrameKind::Focus,
        "follower must not send RESIZE"
    );
    assert_eq!(frame.payload, [1]);
    let display = Display {
        fg: Some("#ffffff".into()),
        bg: Some("#000000".into()),
        cursor: Some("#ff0000".into()),
        cell: Some([8, 16]),
    };
    session.display(&display);
    let frame = read(&mut server).await;
    assert_eq!(frame.kind, FrameKind::Facts);
    let facts = String::from_utf8(frame.payload).unwrap();
    for field in [
        "\"fg\":\"#ffffff\"",
        "\"bg\":\"#000000\"",
        "\"cursor\":\"#ff0000\"",
        "\"cell\":[8,16]",
    ] {
        assert!(facts.contains(field), "{facts}");
    }
    let data = "中😀\r\nhello".as_bytes();
    wire::write_frame(&mut server, 1, FrameKind::Data, data)
        .await
        .unwrap();
    poll_until(&mut session, |s| {
        TextSnapshot::capture(&s.term)
            .plain_text()
            .contains("hello")
    })
    .await;
    let credit = read(&mut server).await;
    assert_eq!(credit.kind, FrameKind::Credit);
    assert_eq!(
        u32::from_le_bytes(credit.payload.try_into().unwrap()),
        data.len() as u32
    );
    wire::write_frame(&mut server, 1, FrameKind::SizeControl, &[80, 0, 24, 0, 1])
        .await
        .unwrap();
    poll_until(&mut session, |s| s.size_control.leads).await;
    let resize = read(&mut server).await;
    assert_eq!(resize.kind, FrameKind::Resize);
    assert_eq!(wire::decode_resize(&resize.payload).unwrap(), (120, 40));
    assert_eq!(
        session.term.columns(),
        80,
        "wait for authoritative SIZE_CONTROL before reflowing"
    );
    wire::write_frame(&mut server, 1, FrameKind::SizeControl, &[120, 0, 40, 0, 1])
        .await
        .unwrap();
    poll_until(&mut session, |s| s.term.columns() == 120).await;
    session.fit(GridSize::new(120, 40));
    assert!(session.write(b"hello"));
    let frame = read(&mut server).await;
    assert_eq!(
        frame.kind,
        FrameKind::Data,
        "confirmed size must not echo RESIZE"
    );
    assert_eq!(frame.payload, b"hello");
    assert!(session.automatic(b"\x1b[1;1R"));
    assert_eq!(read(&mut server).await.kind, FrameKind::AutomaticInput);
    wire::write_frame(&mut server, 1, FrameKind::Close, b"")
        .await
        .unwrap();
    poll_until(&mut session, |s| s.closed).await;
    assert!(!session.write(b"stale"));
    assert!(!session.poll());
}
#[tokio::test]
async fn dropping_session_detaches_its_channel() {
    let (_client, stream, mut server) = attached().await;
    drop(TerminalSession::new(Some(stream), &Settings::default()));
    let frame = read(&mut server).await;
    assert_eq!(frame.channel, 1);
    assert_eq!(frame.kind, FrameKind::Close);
}
