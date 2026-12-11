use boundparse_policy::{Budget, Limits};
use boundparse_source::{SourceError, Spooler};
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct ChunkedInterruptedReader {
    data: Vec<u8>,
    pos: usize,
    chunk_size: usize,
    calls: usize,
}

impl Read for ChunkedInterruptedReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.calls += 1;
        if self.calls % 3 == 1 && self.pos < self.data.len() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "EINTR"));
        }
        if self.pos >= self.data.len() {
            return Ok(0);
        }
        let n = (self.data.len() - self.pos)
            .min(self.chunk_size)
            .min(buf.len());
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[test]
fn spools_short_reads_and_hashes_sha256_blake3_in_one_pass() {
    let payload = b"BoundParse single-pass spool verification payload 0123456789".repeat(20);
    let expected_sha = hex::encode(Sha256::digest(&payload));
    let expected_b3 = hex::encode(blake3::hash(&payload).as_bytes());

    let reader = ChunkedInterruptedReader {
        data: payload.clone(),
        pos: 0,
        chunk_size: 7,
        calls: 0,
    };
    let limits = Limits::default();
    let cancel = AtomicBool::new(false);
    let mut spooled = Spooler::spool_reader(
        reader,
        Some("../../dir/report.txt"),
        Some("text/plain"),
        &limits,
        &cancel,
        None,
    )
    .expect("spool short reads");

    assert_eq!(spooled.size_bytes(), payload.len() as u64);
    assert_eq!(spooled.sha256(), expected_sha);
    assert_eq!(spooled.blake3(), expected_b3);
    assert_eq!(spooled.sanitized_filename(), Some("report.txt"));

    let prefix = spooled.read_prefix(10).expect("prefix");
    assert_eq!(&prefix, &payload[..10]);

    let budget = Budget::new(limits, Arc::new(AtomicBool::new(false)));
    let full = spooled.read_all_checked(&budget).expect("read all");
    assert_eq!(full, payload);
}

#[test]
fn oversize_input_fails_and_cleans_up_temp_spool_file() {
    let tmp_dir = tempfile::tempdir().expect("tempdir");
    let limits = Limits {
        max_input_bytes: 100,
        ..Limits::default()
    };
    let payload = vec![b'X'; 250];
    let cancel = AtomicBool::new(false);
    let err = Spooler::spool_reader(
        io::Cursor::new(payload),
        Some("bomb.bin"),
        None,
        &limits,
        &cancel,
        Some(tmp_dir.path()),
    )
    .expect_err("oversize must fail");

    assert!(matches!(err, SourceError::InputTooLarge { .. }));
    let leftover: Vec<_> = std::fs::read_dir(tmp_dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(
        leftover.is_empty(),
        "temp spool file must be cleaned up: {:?}",
        leftover
    );
}

#[test]
fn cancellation_aborts_spool_and_spool_path_rejects_directories() {
    let tmp_dir = tempfile::tempdir().expect("tempdir");
    let limits = Limits::default();
    let cancel = AtomicBool::new(true);
    let err = Spooler::spool_reader(
        io::Cursor::new(b"hello"),
        None,
        None,
        &limits,
        &cancel,
        Some(tmp_dir.path()),
    )
    .expect_err("cancelled must fail");
    assert!(matches!(err, SourceError::Cancelled));

    cancel.store(false, Ordering::SeqCst);
    let dir_err = Spooler::spool_path(tmp_dir.path(), None, None, &limits, &cancel, None)
        .expect_err("directory must fail");
    assert!(matches!(dir_err, SourceError::NotARegularFile));
}
