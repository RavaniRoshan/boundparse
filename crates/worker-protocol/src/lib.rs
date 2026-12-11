//! Versioned, bounded length-prefixed IPC protocol between supervisor and worker.
#![forbid(unsafe_code)]

use boundparse_model::ExtractOptions;
use boundparse_policy::{CapabilityMatrix, IsolationProfile, Limits};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use thiserror::Error;

/// IPC protocol version checked during handshake.
pub const PROTOCOL_VERSION: u32 = 1;
/// Max payload slice per ResultChunk (well below 1 MiB frame header limit).
pub const RESULT_CHUNK_BYTES: usize = 256 * 1024;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("IPC frame header exceeds maximum allowed size ({len} > {max})")]
    FrameTooLarge { len: usize, max: usize },
    #[error("IPC frame has zero length")]
    EmptyFrame,
    #[error("IPC stream exceeds maximum allowed bytes ({total} > {max})")]
    StreamTooLarge { total: usize, max: usize },
    #[error("IPC handshake version mismatch: worker={found}, expected={expected}")]
    VersionMismatch { expected: u32, found: u32 },
    #[error("IPC unexpected message or request_id mismatch: {0}")]
    ProtocolViolation(String),
    #[error("out-of-order result chunk: expected seq {expected}, got {got}")]
    OutOfOrderChunk { expected: u64, got: u64 },
    #[error("worker reported execution error ({code}): {message}")]
    WorkerReported { code: String, message: String },
    #[error("IPC codec error: {0}")]
    Codec(#[from] serde_json::Error),
    #[error("IPC I/O error: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "msg", rename_all = "snake_case")]
pub enum SupervisorMessage {
    Handshake {
        protocol_version: u32,
        policy_hash: String,
    },
    JobRequest {
        request_id: String,
        filename_hint: Option<String>,
        media_type_hint: Option<String>,
        options: Box<ExtractOptions>,
        limits: Box<Limits>,
        isolation: IsolationProfile,
        scratch_dir: String,
        input_path: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "msg", rename_all = "snake_case")]
pub enum WorkerMessage {
    HandshakeAck {
        protocol_version: u32,
        worker_version: String,
        capabilities: CapabilityMatrix,
    },
    ResultChunk {
        request_id: String,
        seq: u64,
        data: Vec<u8>,
    },
    ResultEnd {
        request_id: String,
        total_chunks: u64,
        total_bytes: u64,
        exit_reason: String,
        peak_memory_bytes: Option<u64>,
        decompressed_bytes: u64,
    },
    Error {
        request_id: String,
        code: String,
        message: String,
    },
}

#[derive(Debug, Clone)]
pub struct WorkerStreamResult {
    pub worker_version: String,
    pub capabilities: CapabilityMatrix,
    pub payload: Vec<u8>,
    pub exit_reason: String,
    pub peak_memory_bytes: Option<u64>,
    pub decompressed_bytes: u64,
}

/// Write a single length-prefixed JSON frame, checking length before sending.
pub fn write_frame<T: Serialize, W: Write>(
    writer: &mut W,
    msg: &T,
    max_frame_bytes: usize,
) -> Result<(), ProtocolError> {
    let encoded = serde_json::to_vec(msg)?;
    if encoded.is_empty() {
        return Err(ProtocolError::EmptyFrame);
    }
    if encoded.len() > max_frame_bytes {
        return Err(ProtocolError::FrameTooLarge {
            len: encoded.len(),
            max: max_frame_bytes,
        });
    }
    let len_u32 = u32::try_from(encoded.len()).map_err(|_| ProtocolError::FrameTooLarge {
        len: encoded.len(),
        max: max_frame_bytes,
    })?;
    writer.write_all(&len_u32.to_le_bytes())?;
    writer.write_all(&encoded)?;
    writer.flush()?;
    Ok(())
}

/// Read a single length-prefixed JSON frame, rejecting oversize lengths BEFORE allocating.
pub fn read_frame<T: DeserializeOwned, R: Read>(
    reader: &mut R,
    max_frame_bytes: usize,
) -> Result<T, ProtocolError> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 {
        return Err(ProtocolError::EmptyFrame);
    }
    if len > max_frame_bytes {
        return Err(ProtocolError::FrameTooLarge {
            len,
            max: max_frame_bytes,
        });
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    let parsed = serde_json::from_slice(&payload)?;
    Ok(parsed)
}

/// Metadata summarizing a chunked worker result stream.
#[derive(Debug, Clone, Copy)]
pub struct WorkerStreamMeta<'a> {
    pub request_id: &'a str,
    pub max_frame_bytes: usize,
    pub max_stream_bytes: usize,
    pub exit_reason: &'a str,
    pub peak_memory_bytes: Option<u64>,
    pub decompressed_bytes: u64,
}

/// Write chunked worker result stream respecting frame and total stream limits.
pub fn write_worker_stream<W: Write>(
    writer: &mut W,
    meta: &WorkerStreamMeta<'_>,
    payload: &[u8],
) -> Result<(), ProtocolError> {
    if payload.len() > meta.max_stream_bytes {
        return Err(ProtocolError::StreamTooLarge {
            total: payload.len(),
            max: meta.max_stream_bytes,
        });
    }
    let mut seq = 0u64;
    for chunk in payload.chunks(RESULT_CHUNK_BYTES) {
        write_frame(
            writer,
            &WorkerMessage::ResultChunk {
                request_id: meta.request_id.to_string(),
                seq,
                data: chunk.to_vec(),
            },
            meta.max_frame_bytes,
        )?;
        seq += 1;
    }
    write_frame(
        writer,
        &WorkerMessage::ResultEnd {
            request_id: meta.request_id.to_string(),
            total_chunks: seq,
            total_bytes: payload.len() as u64,
            exit_reason: meta.exit_reason.to_string(),
            peak_memory_bytes: meta.peak_memory_bytes,
            decompressed_bytes: meta.decompressed_bytes,
        },
        meta.max_frame_bytes,
    )?;
    Ok(())
}

/// Read and validate worker handshake, chunk ordering, total stream size, and terminal summary.
pub fn read_worker_stream<R: Read>(
    reader: &mut R,
    expected_request_id: &str,
    max_frame_bytes: usize,
    max_stream_bytes: usize,
) -> Result<WorkerStreamResult, ProtocolError> {
    let ack: WorkerMessage = read_frame(reader, max_frame_bytes)?;
    let (worker_version, capabilities) = match ack {
        WorkerMessage::HandshakeAck {
            protocol_version,
            worker_version,
            capabilities,
        } => {
            if protocol_version != PROTOCOL_VERSION {
                return Err(ProtocolError::VersionMismatch {
                    expected: PROTOCOL_VERSION,
                    found: protocol_version,
                });
            }
            (worker_version, capabilities)
        }
        WorkerMessage::Error {
            request_id: _,
            code,
            message,
        } => return Err(ProtocolError::WorkerReported { code, message }),
        other => {
            return Err(ProtocolError::ProtocolViolation(format!(
                "expected HandshakeAck, got {other:?}"
            )));
        }
    };

    let mut expected_seq = 0u64;
    let mut payload = Vec::new();

    loop {
        let msg: WorkerMessage = read_frame(reader, max_frame_bytes)?;
        match msg {
            WorkerMessage::ResultChunk {
                request_id,
                seq,
                data,
            } => {
                if request_id != expected_request_id {
                    return Err(ProtocolError::ProtocolViolation(format!(
                        "mismatched request_id '{request_id}'"
                    )));
                }
                if seq != expected_seq {
                    return Err(ProtocolError::OutOfOrderChunk {
                        expected: expected_seq,
                        got: seq,
                    });
                }
                let next_len =
                    payload
                        .len()
                        .checked_add(data.len())
                        .ok_or(ProtocolError::StreamTooLarge {
                            total: usize::MAX,
                            max: max_stream_bytes,
                        })?;
                if next_len > max_stream_bytes {
                    return Err(ProtocolError::StreamTooLarge {
                        total: next_len,
                        max: max_stream_bytes,
                    });
                }
                payload.extend_from_slice(&data);
                expected_seq += 1;
            }
            WorkerMessage::ResultEnd {
                request_id,
                total_chunks,
                total_bytes,
                exit_reason,
                peak_memory_bytes,
                decompressed_bytes,
            } => {
                if request_id != expected_request_id {
                    return Err(ProtocolError::ProtocolViolation(format!(
                        "mismatched request_id '{request_id}' on ResultEnd"
                    )));
                }
                if total_chunks != expected_seq || total_bytes != payload.len() as u64 {
                    return Err(ProtocolError::ProtocolViolation(format!(
                        "summary mismatch: chunks {total_chunks}!={expected_seq} or bytes {total_bytes}!={}",
                        payload.len()
                    )));
                }
                return Ok(WorkerStreamResult {
                    worker_version,
                    capabilities,
                    payload,
                    exit_reason,
                    peak_memory_bytes,
                    decompressed_bytes,
                });
            }
            WorkerMessage::Error {
                request_id: _,
                code,
                message,
            } => return Err(ProtocolError::WorkerReported { code, message }),
            WorkerMessage::HandshakeAck { .. } => {
                return Err(ProtocolError::ProtocolViolation(
                    "duplicate HandshakeAck".to_string(),
                ));
            }
        }
    }
}
