//! Pure-Rust Framed Socket client and sidecar `hc` discovery for `herdr-core`.

pub mod attach;
pub mod client;
pub mod discovery;
pub mod types;
pub mod wire;

pub use attach::{AttachEvent, AttachStream};
pub use client::{ClientError, ConnectionEpochs, CoreClient, wait_terminal_cancellable};
pub use discovery::{
    CoreTarget, DiscoveryError, normalize_session, resolve_hc_binary, resolve_socket_path,
    start_core_server,
};
pub use types::*;
pub use wire::{Frame, FrameKind, SizeControl};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, BufReader};

    #[tokio::test]
    async fn mocked_framed_handshake_rpc_events_and_attach_flow() {
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);

        let server = tokio::spawn(async move {
            let (read_half, mut write_half) = tokio::io::split(server_io);
            let mut reader = BufReader::new(read_half);

            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let hello_req: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(hello_req["method"], "hello");
            assert_eq!(hello_req["params"]["framed"], true);

            let hello_resp = json!({
                "jsonrpc": "2.0",
                "id": hello_req["id"],
                "result": {
                    "generation": 1,
                    "version": "0.1.23",
                    "core": { "id": "c1", "name": "test-core" },
                    "framed": true,
                    "methods": ["server.status", "terminal.attach"],
                    "features": []
                }
            });
            tokio::io::AsyncWriteExt::write_all(
                &mut write_half,
                format!("{hello_resp}\n").as_bytes(),
            )
            .await
            .unwrap();

            // Next expect terminal.attach on channel 0.
            let frame = wire::read_frame(&mut reader).await.unwrap().unwrap();
            assert_eq!(frame.channel, 0);
            assert_eq!(frame.kind, FrameKind::Data);
            let req: Value = serde_json::from_slice(&frame.payload).unwrap();
            assert_eq!(req["method"], "terminal.attach");

            let resp = json!({
                "jsonrpc": "2.0",
                "id": req["id"],
                "result": {
                    "channel": 5,
                    "resize_notifications": true,
                    "automatic_input": true,
                    "size_control": true,
                    "terminal": {
                        "address": "t1",
                        "labels": {},
                        "argv": ["zsh"],
                        "cwd": "/tmp",
                        "state": "live",
                        "created_ms": 1,
                        "screen": "exact",
                        "cols": 80,
                        "rows": 24
                    }
                }
            });
            wire::write_frame(
                &mut write_half,
                0,
                FrameKind::Data,
                &serde_json::to_vec(&resp).unwrap(),
            )
            .await
            .unwrap();

            // Send an event notification on channel 0, plus terminal data exceeding CREDIT_THRESHOLD.
            let ev = json!({
                "jsonrpc": "2.0",
                "method": "event",
                "params": {
                    "seq": 2,
                    "type": "status",
                    "terminal": "t1",
                    "data": { "status": { "state": "working" } }
                }
            });
            wire::write_frame(
                &mut write_half,
                0,
                FrameKind::Data,
                &serde_json::to_vec(&ev).unwrap(),
            )
            .await
            .unwrap();

            let big = vec![b'x'; wire::CREDIT_THRESHOLD + 64];
            wire::write_frame(&mut write_half, 5, FrameKind::Data, &big)
                .await
                .unwrap();

            // Expect automatic CREDIT frame from AttachStream.
            let credit_frame = wire::read_frame(&mut reader).await.unwrap().unwrap();
            assert_eq!(credit_frame.channel, 5);
            assert_eq!(credit_frame.kind, FrameKind::Credit);
            assert_eq!(
                u32::from_le_bytes(credit_frame.payload.try_into().unwrap()) as usize,
                wire::CREDIT_THRESHOLD + 64
            );
        });

        let epochs = ConnectionEpochs::default();
        let client = CoreClient::from_stream(client_io, epochs.next_epoch())
            .await
            .unwrap();
        assert_eq!(client.epoch(), 1);
        assert_eq!(client.hello_info().version, "0.1.23");

        let mut events_rx = client.take_events_receiver().await.unwrap();
        let (_res, mut stream) = client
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

        match events_rx.recv().await.unwrap() {
            SubscriptionMessage::Event(ev) => {
                assert_eq!(ev.kind, "status");
                assert_eq!(ev.terminal.as_deref(), Some("t1"));
            }
            other => panic!("unexpected event: {other:?}"),
        }

        match stream.recv().await.unwrap() {
            AttachEvent::Data(bytes) => {
                assert_eq!(bytes.len(), wire::CREDIT_THRESHOLD + 64);
            }
            other => panic!("unexpected attach event: {other:?}"),
        }

        server.await.unwrap();
    }

    #[tokio::test]
    async fn framed_events_subscribe_channel_streams_lines_and_replenishes_credit() {
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);

        let server = tokio::spawn(async move {
            let (read_half, mut write_half) = tokio::io::split(server_io);
            let mut reader = BufReader::new(read_half);

            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let hello_req: Value = serde_json::from_str(&line).unwrap();
            let hello_resp = json!({
                "jsonrpc": "2.0",
                "id": hello_req["id"],
                "result": {
                    "generation": 1,
                    "version": "0.1.23",
                    "core": { "id": "c1", "name": "test-core" },
                    "framed": true
                }
            });
            tokio::io::AsyncWriteExt::write_all(
                &mut write_half,
                format!("{hello_resp}\n").as_bytes(),
            )
            .await
            .unwrap();

            let frame = wire::read_frame(&mut reader).await.unwrap().unwrap();
            let req: Value = serde_json::from_slice(&frame.payload).unwrap();
            assert_eq!(req["method"], "events.subscribe");

            let resp = json!({
                "jsonrpc": "2.0",
                "id": req["id"],
                "result": {
                    "channel": 1,
                    "seq": 10,
                    "terminals": []
                }
            });
            wire::write_frame(
                &mut write_half,
                0,
                FrameKind::Data,
                &serde_json::to_vec(&resp).unwrap(),
            )
            .await
            .unwrap();

            let ev1 = json!({
                "jsonrpc": "2.0",
                "method": "event",
                "params": {
                    "seq": 11,
                    "type": "doc",
                    "data": { "name": "herdr-ui.state", "version": 1 }
                }
            });
            let ev2 = json!({
                "jsonrpc": "2.0",
                "method": "heartbeat",
                "params": {}
            });
            let batch = format!("{ev1}\n{ev2}\n");
            wire::write_frame(&mut write_half, 1, FrameKind::Data, batch.as_bytes())
                .await
                .unwrap();

            let credit = wire::read_frame(&mut reader).await.unwrap().unwrap();
            assert_eq!(credit.channel, 1);
            assert_eq!(credit.kind, FrameKind::Credit);
            assert_eq!(
                u32::from_le_bytes(credit.payload.try_into().unwrap()) as usize,
                batch.len()
            );
        });

        let client = CoreClient::from_stream(client_io, 1).await.unwrap();
        let mut events_rx = client.take_events_receiver().await.unwrap();
        let sub = client.events_subscribe(None, &[], None).await.unwrap();
        assert_eq!(sub.channel, Some(1));
        assert_eq!(sub.seq, 10);

        match events_rx.recv().await.unwrap() {
            SubscriptionMessage::Event(ev) => assert_eq!(ev.kind, "doc"),
            other => panic!("unexpected: {other:?}"),
        }
        assert!(matches!(
            events_rx.recv().await.unwrap(),
            SubscriptionMessage::Heartbeat
        ));
        server.await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires local `hc` binary; run explicitly for isolated daemon e2e"]
    async fn isolated_hc_daemon_round_trip() {
        let dir = std::path::PathBuf::from(format!("/tmp/hc-cc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("test.sock");
        let target = CoreTarget {
            socket: Some(sock.clone()),
            session: Some(format!("cc{}", std::process::id())),
            ..Default::default()
        };

        // Ensure local `hc` exists before attempting live round-trip.
        let _bin = resolve_hc_binary(None).expect("local hc binary required for ignored test");
        let client = CoreClient::connect(&target, 1).await.unwrap();
        let status = client.server_status().await.unwrap();
        assert!(!status.version.is_empty());

        let mut events_rx = client.take_events_receiver().await.unwrap();
        let sub = client.events_subscribe(None, &[], None).await.unwrap();
        assert!(sub.channel.is_some());

        let machines = client.machine_list().await.unwrap();
        assert!(machines.machines.is_empty());

        let doc_res = client
            .doc_update_with_retry("herdr-ui.test", None, 3, |_| json!({ "ok": true }))
            .await
            .unwrap();
        assert!(doc_res.version >= 1);

        let loaded = client.doc_get("herdr-ui.test", None).await.unwrap();
        assert_eq!(loaded.value["ok"], true);

        let run_rec = client
            .terminal_run(&RunParams {
                argv: vec!["/bin/echo".into(), "live".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(run_rec.address, "t1");

        let mut saw_doc = false;
        let mut saw_created = false;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline && (!saw_doc || !saw_created) {
            if let Ok(Some(SubscriptionMessage::Event(ev))) =
                tokio::time::timeout(std::time::Duration::from_secs(1), events_rx.recv()).await
            {
                if ev.kind == "doc" {
                    saw_doc = true;
                }
                if ev.kind == "created" && ev.terminal.as_deref() == Some("t1") {
                    saw_created = true;
                }
            }
        }
        assert!(
            saw_doc,
            "expected doc event over framed subscription channel"
        );
        assert!(
            saw_created,
            "expected created event over framed subscription channel"
        );

        let sleep_rec = client
            .terminal_run(&RunParams {
                argv: vec!["/bin/sleep".into(), "3".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        let (_attach_res, mut stream) = client
            .terminal_attach(&AttachParams {
                terminal: sleep_rec.address.clone(),
                cols: 80,
                rows: 24,
                history: 1000,
                observe: false,
                resize_notifications: true,
                size_control: true,
                resumed: false,
                display: None,
                caller: None,
            })
            .await
            .unwrap();
        assert!(
            stream.size_control().leads,
            "non-observing viewer should lead terminal size"
        );
        let first_frame = tokio::time::timeout(std::time::Duration::from_secs(2), stream.recv())
            .await
            .expect("timed out waiting for initial terminal attach frame");
        assert!(
            matches!(first_frame, Some(AttachEvent::Data(_))),
            "expected initial paint Data frame, got {first_frame:?}"
        );
        assert!(stream.resize(100, 30));
        stream.detach();
        let _ = client.terminal_kill(&sleep_rec.address).await;

        let _ = client.server_stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn terminal_put_sends_base64_and_decodes_result() {
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let server = tokio::spawn(async move {
            let (read_half, mut write_half) = tokio::io::split(server_io);
            let mut reader = BufReader::new(read_half);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let hello_req: Value = serde_json::from_str(&line).unwrap();
            let hello_resp = json!({
                "jsonrpc": "2.0",
                "id": hello_req["id"],
                "result": {
                    "generation": 1,
                    "version": "0.1.23",
                    "core": { "id": "c1", "name": "test-core" },
                    "framed": true,
                    "methods": ["terminal.put"],
                    "features": []
                }
            });
            tokio::io::AsyncWriteExt::write_all(
                &mut write_half,
                format!("{hello_resp}\n").as_bytes(),
            )
            .await
            .unwrap();
            let frame = wire::read_frame(&mut reader).await.unwrap().unwrap();
            let req: Value = serde_json::from_slice(&frame.payload).unwrap();
            assert_eq!(req["method"], "terminal.put");
            assert_eq!(req["params"]["terminal"], "t1");
            assert_eq!(req["params"]["name"], "pasted-image.png");
            use base64::Engine as _;
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(req["params"]["data"].as_str().unwrap())
                .unwrap();
            assert_eq!(decoded, b"png-bytes");
            let resp = json!({
                "jsonrpc": "2.0",
                "id": req["id"],
                "result": { "path": "/tmp/herdr/t1/pasted-image.png", "bytes": 9 }
            });
            wire::write_frame(
                &mut write_half,
                0,
                FrameKind::Data,
                &serde_json::to_vec(&resp).unwrap(),
            )
            .await
            .unwrap();
        });
        let epochs = ConnectionEpochs::default();
        let client = CoreClient::from_stream(client_io, epochs.next_epoch())
            .await
            .unwrap();
        let result = client
            .terminal_put("t1", "pasted-image.png", b"png-bytes")
            .await
            .unwrap();
        assert_eq!(result.path, "/tmp/herdr/t1/pasted-image.png");
        assert_eq!(result.bytes, 9);
        assert!(client.terminal_put("t1", "x", &[]).await.is_err());
        let _ = client.server_stop().await;
        server.await.unwrap();
    }
}
