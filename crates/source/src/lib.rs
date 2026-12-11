//! Bounded single-pass input spooling, streaming SHA-256/BLAKE3 hashing, and verified read handles.
#![forbid(unsafe_code)]

use boundparse_model::sanitize_display_name;
use boundparse_policy::{Budget, BudgetError, BudgetKind, Limits};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::NamedTempFile;
use thiserror::Error;

const READ_CHUNK_SIZE: usize = 64 * 1024;

#[derive(Debug, Error)]
pub enum SourceError {
    #[error("input exceeds configured maximum of {max} bytes (read {read} bytes)")]
    InputTooLarge { read: u64, max: u64 },
    #[error("input reading cancelled")]
    Cancelled,
    #[error("path is not a regular file")]
    NotARegularFile,
    #[error("budget error: {0}")]
    Budget(#[from] BudgetError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

enum SpoolBacking {
    Temp(NamedTempFile),
    File(File),
}

/// Verified, hashed, seekable single-pass input source.
pub struct SpooledInput {
    backing: SpoolBacking,
    size_bytes: u64,
    sha256: String,
    blake3: String,
    prefix_cache: Vec<u8>,
    sanitized_filename: Option<String>,
    original_filename_b64: Option<String>,
    media_type_hint: Option<String>,
}

impl std::fmt::Debug for SpooledInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpooledInput")
            .field("size_bytes", &self.size_bytes)
            .field("sha256", &self.sha256)
            .field("sanitized_filename", &self.sanitized_filename)
            .finish()
    }
}

impl SpooledInput {
    pub fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub fn blake3(&self) -> &str {
        &self.blake3
    }

    pub fn sanitized_filename(&self) -> Option<&str> {
        self.sanitized_filename.as_deref()
    }

    pub fn original_filename_b64(&self) -> Option<&str> {
        self.original_filename_b64.as_deref()
    }

    pub fn media_type_hint(&self) -> Option<&str> {
        self.media_type_hint.as_deref()
    }

    pub fn temp_path(&self) -> Option<&Path> {
        match &self.backing {
            SpoolBacking::Temp(tf) => Some(tf.path()),
            SpoolBacking::File(_) => None,
        }
    }

    /// Clone the underlying OS file descriptor rewound to byte 0 without path re-resolution.
    pub fn open_handle(&self) -> Result<File, SourceError> {
        let mut cloned = match &self.backing {
            SpoolBacking::Temp(tf) => tf.as_file().try_clone()?,
            SpoolBacking::File(f) => f.try_clone()?,
        };
        cloned.seek(SeekFrom::Start(0))?;
        Ok(cloned)
    }

    /// Read up to `max_bytes` from byte 0 of the verified handle.
    pub fn read_prefix(&mut self, max_bytes: usize) -> Result<Vec<u8>, SourceError> {
        let cap = (self.size_bytes as usize).min(max_bytes);
        if self.prefix_cache.len() >= cap {
            return Ok(self.prefix_cache[..cap].to_vec());
        }
        let mut handle = self.open_handle()?;
        let mut buf = vec![0u8; cap];
        let mut filled = 0usize;
        while filled < cap {
            match handle.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(SourceError::Io(e)),
            }
        }
        buf.truncate(filled);
        Ok(buf)
    }

    /// Read full stream into memory strictly gated by `Budget` at depth 0, or bounded without
    /// altering top-level `InputBytes` expansion baseline at nested `embedded_depth > 0`.
    pub fn read_all_at_depth(
        &mut self,
        budget: &Budget,
        embedded_depth: u32,
    ) -> Result<Vec<u8>, SourceError> {
        budget.checkpoint()?;
        if self.size_bytes > budget.limits().max_input_bytes {
            return Err(SourceError::InputTooLarge {
                read: self.size_bytes,
                max: budget.limits().max_input_bytes,
            });
        }
        if self.size_bytes as usize <= self.prefix_cache.len() {
            let len = self.size_bytes as usize;
            if embedded_depth == 0 && len > 0 {
                budget.consume(BudgetKind::InputBytes, len as u64)?;
            }
            return Ok(self.prefix_cache[..len].to_vec());
        }
        let mut handle = self.open_handle()?;
        let mut out = Vec::with_capacity((self.size_bytes as usize).min(4 * 1024 * 1024));
        if !self.prefix_cache.is_empty() {
            if embedded_depth == 0 {
                budget.consume(BudgetKind::InputBytes, self.prefix_cache.len() as u64)?;
            }
            out.extend_from_slice(&self.prefix_cache);
            handle.seek(SeekFrom::Start(self.prefix_cache.len() as u64))?;
        }
        let mut chunk = [0u8; READ_CHUNK_SIZE];
        loop {
            budget.checkpoint()?;
            let n = match handle.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(SourceError::Io(e)),
            };
            if embedded_depth == 0 {
                budget.consume(BudgetKind::InputBytes, n as u64)?;
            } else if out.len().saturating_add(n) as u64 > budget.limits().max_input_bytes {
                return Err(SourceError::InputTooLarge {
                    read: (out.len() + n) as u64,
                    max: budget.limits().max_input_bytes,
                });
            }
            out.extend_from_slice(&chunk[..n]);
        }
        Ok(out)
    }

    /// Read full stream into memory strictly gated by `Budget`.
    pub fn read_all_checked(&mut self, budget: &Budget) -> Result<Vec<u8>, SourceError> {
        self.read_all_at_depth(budget, 0)
    }
}

fn read_and_hash<R: Read, W: Write>(
    mut reader: R,
    mut writer: Option<&mut W>,
    max_input_bytes: u64,
    cancel: &AtomicBool,
) -> Result<(u64, String, String, Vec<u8>), SourceError> {
    let mut sha = Sha256::new();
    let mut b3 = blake3::Hasher::new();
    let mut total: u64 = 0;
    let mut prefix_cache = Vec::new();
    let mut buf = [0u8; READ_CHUNK_SIZE];

    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(SourceError::Cancelled);
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(SourceError::Io(e)),
        };
        let next_total = total
            .checked_add(n as u64)
            .ok_or(SourceError::InputTooLarge {
                read: u64::MAX,
                max: max_input_bytes,
            })?;
        if next_total > max_input_bytes {
            return Err(SourceError::InputTooLarge {
                read: next_total,
                max: max_input_bytes,
            });
        }
        if let Some(w) = writer.as_deref_mut() {
            w.write_all(&buf[..n])?;
        }
        if prefix_cache.len() < READ_CHUNK_SIZE {
            let take = n.min(READ_CHUNK_SIZE - prefix_cache.len());
            if prefix_cache.is_empty() {
                prefix_cache.reserve(take);
            }
            prefix_cache.extend_from_slice(&buf[..take]);
        }
        sha.update(&buf[..n]);
        b3.update(&buf[..n]);
        total = next_total;
    }

    Ok((
        total,
        hex::encode(sha.finalize()),
        hex::encode(b3.finalize().as_bytes()),
        prefix_cache,
    ))
}

fn sanitize_hints(
    filename_hint: Option<&str>,
    media_type_hint: Option<&str>,
) -> (Option<String>, Option<String>, Option<String>) {
    let (sanitized_filename, original_filename_b64) = match filename_hint {
        Some(name) => {
            let (s, b) = sanitize_display_name(name.as_bytes());
            (Some(s), Some(b))
        }
        None => (None, None),
    };
    (
        sanitized_filename,
        original_filename_b64,
        media_type_hint.map(str::to_string),
    )
}

/// Spools streams and verified paths once while hashing.
pub struct Spooler;

impl Spooler {
    /// Spool an arbitrary reader once into a bounded temporary file while hashing SHA-256 and BLAKE3.
    pub fn spool_reader<R: Read>(
        reader: R,
        filename_hint: Option<&str>,
        media_type_hint: Option<&str>,
        limits: &Limits,
        cancel: &AtomicBool,
        spool_dir: Option<&Path>,
    ) -> Result<SpooledInput, SourceError> {
        if cancel.load(Ordering::Acquire) {
            return Err(SourceError::Cancelled);
        }
        let mut tmp = match spool_dir {
            Some(dir) => NamedTempFile::new_in(dir)?,
            None => NamedTempFile::new()?,
        };
        let (total, sha256, blake3, prefix_cache) = read_and_hash(
            reader,
            Some(tmp.as_file_mut()),
            limits.max_input_bytes,
            cancel,
        )?;
        tmp.flush()?;
        tmp.as_file_mut().seek(SeekFrom::Start(0))?;
        let (sanitized_filename, original_filename_b64, media_type_hint) =
            sanitize_hints(filename_hint, media_type_hint);

        Ok(SpooledInput {
            backing: SpoolBacking::Temp(tmp),
            size_bytes: total,
            sha256,
            blake3,
            prefix_cache,
            sanitized_filename,
            original_filename_b64,
            media_type_hint,
        })
    }

    /// Open a filesystem path once, verify regular-file metadata on the opened descriptor, hash once, and rewind.
    pub fn spool_path(
        path: &Path,
        filename_hint: Option<&str>,
        media_type_hint: Option<&str>,
        limits: &Limits,
        cancel: &AtomicBool,
        _spool_dir: Option<&Path>,
    ) -> Result<SpooledInput, SourceError> {
        if cancel.load(Ordering::Acquire) {
            return Err(SourceError::Cancelled);
        }
        let mut file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(SourceError::NotARegularFile);
        }
        if meta.len() > limits.max_input_bytes {
            return Err(SourceError::InputTooLarge {
                read: meta.len(),
                max: limits.max_input_bytes,
            });
        }
        let (total, sha256, blake3, prefix_cache) = read_and_hash(
            &mut file,
            Option::<&mut File>::None,
            limits.max_input_bytes,
            cancel,
        )?;
        file.seek(SeekFrom::Start(0))?;

        let inferred_name = filename_hint
            .map(str::to_string)
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()));
        let (sanitized_filename, original_filename_b64, media_type_hint) =
            sanitize_hints(inferred_name.as_deref(), media_type_hint);

        Ok(SpooledInput {
            backing: SpoolBacking::File(file),
            size_bytes: total,
            sha256,
            blake3,
            prefix_cache,
            sanitized_filename,
            original_filename_b64,
            media_type_hint,
        })
    }

    /// Wrap an already-opened verified file descriptor without path resolution or extra temp copy.
    pub fn from_verified_file(
        mut file: File,
        filename_hint: Option<&str>,
        media_type_hint: Option<&str>,
        limits: &Limits,
        cancel: &AtomicBool,
    ) -> Result<SpooledInput, SourceError> {
        file.seek(SeekFrom::Start(0))?;
        let (total, sha256, blake3, prefix_cache) = read_and_hash(
            &mut file,
            Option::<&mut File>::None,
            limits.max_input_bytes,
            cancel,
        )?;
        file.seek(SeekFrom::Start(0))?;
        let (sanitized_filename, original_filename_b64, media_type_hint) =
            sanitize_hints(filename_hint, media_type_hint);

        Ok(SpooledInput {
            backing: SpoolBacking::File(file),
            size_bytes: total,
            sha256,
            blake3,
            prefix_cache,
            sanitized_filename,
            original_filename_b64,
            media_type_hint,
        })
    }
}
