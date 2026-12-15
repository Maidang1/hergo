//! Pure-Rust Framed Socket client and sidecar `hc` discovery for `herdr-core`.

pub mod attach;
pub mod client;
pub mod config;
pub mod discovery;
pub mod types;
pub mod wire;

pub use attach::{AttachEvent, AttachStream};
pub use client::{ClientError, ConnectionEpochs, CoreClient, wait_terminal_cancellable};
pub use config::{
    CoreConfig, HcTemplateFile, core_config_dir, core_config_path, delete_hc_template,
    load_core_config, read_hc_template, save_core_config, templates_dir, validate_template_name,
    write_hc_template,
};
pub use discovery::{
    CoreTarget, DiscoveryError, normalize_session, resolve_hc_binary, resolve_socket_path,
    run_hc_update, start_core_server,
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

        // Exercise terminal.get, terminal.keep, terminal.label, terminal.keys, terminal.read.
        let got = client.terminal_get(&sleep_rec.address).await.unwrap();
        assert_eq!(got.address, sleep_rec.address);

        let kept = client
            .terminal_keep(&sleep_rec.address, true)
            .await
            .unwrap();
        assert!(kept.keep);

        let mut lbls = std::collections::HashMap::new();
        lbls.insert("role".into(), "tester".into());
        let labeled = client
            .terminal_label(&sleep_rec.address, lbls)
            .await
            .unwrap();
        assert_eq!(
            labeled.labels.get("role").map(String::as_str),
            Some("tester")
        );

        let _keys_res = client
            .terminal_keys_info(&sleep_rec.address, &["ctrl+c".into()])
            .await
            .unwrap();

        let _read_res = client
            .terminal_read(&sleep_rec.address, Some(50))
            .await
            .unwrap();

        // Exercise rpc.discover.
        let schema = client.rpc_discover().await.unwrap();
        assert!(schema.get("methods").and_then(Value::as_array).is_some());

        // Exercise machine.exec and file.{write,read,edit} inside isolated temp dir.
        let dir_str = dir.display().to_string();
        let exec_res = client
            .machine_exec_params(&ExecParams {
                argv: vec!["/bin/echo".into(), "exec-ok".into()],
                cwd: Some(dir_str.clone()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(exec_res.code, Some(0));
        assert_eq!(
            String::from_utf8_lossy(&exec_res.stdout_bytes().unwrap()).trim(),
            "exec-ok"
        );

        let sample_path = dir.join("e2e-file.txt");
        let sample_str = sample_path.display().to_string();
        let write_res = client
            .file_write(&sample_str, b"alpha\nbeta\n", None, Some(&dir_str))
            .await
            .unwrap();
        assert!(write_res.bytes > 0);

        let edit_res = client
            .file_edit(
                &sample_str,
                &[Edit {
                    old: "beta".into(),
                    new: "gamma".into(),
                }],
                None,
                Some(&dir_str),
            )
            .await
            .unwrap();
        assert!(edit_res.bytes > 0);

        let read_file_res = client
            .file_read(&sample_str, None, Some(&dir_str), None, None)
            .await
            .unwrap();
        assert_eq!(read_file_res.text, "alpha\ngamma\n");

        // Exercise wait_terminal_cancellable and events_subscribe_with(children_of).
        let short_rec = client
            .terminal_run(&RunParams {
                argv: vec!["/bin/echo".into(), "wait-done".into()],
                cwd: Some(dir_str.clone()),
                ..Default::default()
            })
            .await
            .unwrap();
        let waited =
            wait_terminal_cancellable(&target, Some(&short_rec.address), None, None, Some(5.0))
                .await
                .unwrap();
        assert!(waited.ended || waited.reason == "exited" || waited.reason == "timeout");

        let sub_client = CoreClient::connect(&target, 2).await.unwrap();
        let sub_child = sub_client
            .events_subscribe_with(None, Some(&sleep_rec.address), &[], None)
            .await
            .unwrap();
        assert!(sub_child.channel.is_some());
        drop(sub_client);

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

    #[tokio::test]
    async fn decodes_openrpc_exec_invites_network_and_observe_leads_false() {
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let server = tokio::spawn(async move {
            let (read_half, mut write_half) = tokio::io::split(server_io);
            let mut reader = BufReader::new(read_half);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let hello_req: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(hello_req["params"]["generation"], 1);
            let hello_resp = json!({
                "jsonrpc": "2.0",
                "id": hello_req["id"],
                "result": {
                    "generation": 1,
                    "version": "0.1.23",
                    "core": { "id": "c1", "name": "test-core" },
                    "framed": true,
                    "methods": ["machine.exec", "terminal.attach"],
                    "features": ["size_control"],
                    "login_session": { "id": "501", "user": "alice", "gui": true }
                }
            });
            tokio::io::AsyncWriteExt::write_all(
                &mut write_half,
                format!("{hello_resp}\n").as_bytes(),
            )
            .await
            .unwrap();

            // 1. terminal.attach with observe=true
            let frame = wire::read_frame(&mut reader).await.unwrap().unwrap();
            let req: Value = serde_json::from_slice(&frame.payload).unwrap();
            assert_eq!(req["method"], "terminal.attach");
            assert_eq!(req["params"]["observe"], true);
            let attach_resp = json!({
                "jsonrpc": "2.0",
                "id": req["id"],
                "result": {
                    "channel": 2,
                    "resize_notifications": true,
                    "automatic_input": true,
                    "size_control": true,
                    "terminal": {
                        "address": "t1",
                        "state": "live",
                        "cols": 80,
                        "rows": 24
                    }
                }
            });
            wire::write_frame(
                &mut write_half,
                0,
                FrameKind::Data,
                &serde_json::to_vec(&attach_resp).unwrap(),
            )
            .await
            .unwrap();

            // 2. machine.exec
            let frame2 = wire::read_frame(&mut reader).await.unwrap().unwrap();
            let req2: Value = serde_json::from_slice(&frame2.payload).unwrap();
            assert_eq!(req2["method"], "machine.exec");
            assert_eq!(req2["params"]["env"]["LC_ALL"], "C");
            use base64::Engine as _;
            let exec_resp = json!({
                "jsonrpc": "2.0",
                "id": req2["id"],
                "result": {
                    "code": 0,
                    "ms": 14,
                    "stdout": base64::engine::general_purpose::STANDARD.encode(b"hello\n"),
                    "stderr": "",
                    "timed_out": false,
                    "truncated": false
                }
            });
            wire::write_frame(
                &mut write_half,
                0,
                FrameKind::Data,
                &serde_json::to_vec(&exec_resp).unwrap(),
            )
            .await
            .unwrap();
        });

        let client = CoreClient::from_stream(client_io, 1).await.unwrap();
        assert!(client.supports_method("machine.exec"));
        assert!(!client.supports_method("network.status"));
        assert!(client.supports_feature("size_control"));
        assert_eq!(
            client
                .hello_info()
                .login_session
                .as_ref()
                .map(|s| s.user.as_str()),
            Some("alice")
        );

        let (_res, stream) = client
            .terminal_attach(&AttachParams {
                terminal: "t1".into(),
                cols: 80,
                rows: 24,
                history: 0,
                observe: true,
                resize_notifications: true,
                size_control: true,
                resumed: false,
                display: None,
                caller: None,
            })
            .await
            .unwrap();
        assert!(
            !stream.size_control().leads,
            "observer attach must not claim size leadership"
        );

        let mut env = std::collections::BTreeMap::new();
        env.insert("LC_ALL".into(), "C".into());
        let exec = client
            .machine_exec_params(&ExecParams {
                argv: vec!["echo".into(), "hello".into()],
                env,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(exec.code, Some(0));
        assert_eq!(exec.ms, 14);
        assert_eq!(exec.stdout_bytes().unwrap(), b"hello\n");
        stream.detach();
        server.await.unwrap();
    }
}
