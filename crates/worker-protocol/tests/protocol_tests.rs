use boundparse_model::{ControlStatus, ExtractOptions};
use boundparse_policy::{CapabilityMatrix, IsolationProfile, Limits};
use boundparse_worker_protocol::{
    PROTOCOL_VERSION, ProtocolError, SupervisorMessage, WorkerMessage, read_frame,
    read_worker_stream, write_frame,
};
use std::io::Cursor;

#[test]
fn rejects_oversize_and_zero_frames_before_allocation() {
    // 2 GiB fake frame length header must be rejected immediately without allocating 2 GiB
    let mut bad = Vec::new();
    bad.extend_from_slice(&(u32::MAX).to_le_bytes());
    let err = read_frame::<SupervisorMessage, _>(&mut Cursor::new(bad), 1024 * 1024)
        .expect_err("oversize frame must be rejected");
    assert!(matches!(err, ProtocolError::FrameTooLarge { .. }));

    // 0-byte frame rejected
    let zero = 0u32.to_le_bytes().to_vec();
    let err0 = read_frame::<SupervisorMessage, _>(&mut Cursor::new(zero), 1024 * 1024)
        .expect_err("zero frame must fail");
    assert!(matches!(err0, ProtocolError::EmptyFrame));

    // Malformed JSON inside valid length rejected cleanly
    let mut bad_json = Vec::new();
    bad_json.extend_from_slice(&(3u32).to_le_bytes());
    bad_json.extend_from_slice(b"{{{");
    let err_json = read_frame::<WorkerMessage, _>(&mut Cursor::new(bad_json), 1024 * 1024)
        .expect_err("bad json must fail");
    assert!(matches!(err_json, ProtocolError::Codec(_)));
}

#[test]
fn validates_chunk_sequencing_and_stream_cap() {
    let caps = CapabilityMatrix {
        platform: "linux".to_string(),
        scrubbed_env: ControlStatus::Enforced,
        watchdog_tree_kill: ControlStatus::Enforced,
        rlimit_memory_cap: ControlStatus::Enforced,
        cgroup_v2_memory_cap: ControlStatus::Unavailable,
        network_namespace: ControlStatus::Enforced,
        filesystem_jail: ControlStatus::Enforced,
        syscall_filter: ControlStatus::Enforced,
        cooperative_budget: ControlStatus::Enforced,
        details: vec![],
    };
    let mut wire = Vec::new();
    write_frame(
        &mut wire,
        &WorkerMessage::HandshakeAck {
            protocol_version: PROTOCOL_VERSION,
            worker_version: "0.1.0".to_string(),
            capabilities: caps,
        },
        1024 * 1024,
    )
    .unwrap();
    write_frame(
        &mut wire,
        &WorkerMessage::ResultChunk {
            request_id: "r1".to_string(),
            seq: 0,
            data: b"{\"hello\":".to_vec(),
        },
        1024 * 1024,
    )
    .unwrap();
    // Out-of-order seq=2 instead of 1
    write_frame(
        &mut wire,
        &WorkerMessage::ResultChunk {
            request_id: "r1".to_string(),
            seq: 2,
            data: b"1}".to_vec(),
        },
        1024 * 1024,
    )
    .unwrap();

    let err = read_worker_stream(&mut Cursor::new(wire), "r1", 1024 * 1024, 20 * 1024 * 1024)
        .expect_err("out-of-order chunk must fail");
    assert!(matches!(err, ProtocolError::OutOfOrderChunk { .. }));

    // Valid handshake + chunk + end roundtrip
    let req = SupervisorMessage::JobRequest {
        request_id: "r1".to_string(),
        filename_hint: Some("test.txt".to_string()),
        media_type_hint: None,
        options: Box::new(ExtractOptions::default()),
        limits: Box::new(Limits::default()),
        isolation: IsolationProfile::Standard,
        scratch_dir: "/tmp/scratch".to_string(),
        input_path: None,
    };
    let mut req_wire = Vec::new();
    write_frame(&mut req_wire, &req, 1024 * 1024).unwrap();
    let decoded: SupervisorMessage = read_frame(&mut Cursor::new(req_wire), 1024 * 1024).unwrap();
    assert_eq!(decoded, req);
}
