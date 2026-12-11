use boundparse_model::{Completeness, ExtractOptions, Extraction};
use boundparse_policy::CacheConfig;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("cache directory required when cache is enabled")]
    MissingDir,
    #[error("cache SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("cache serialization error: {0}")]
    Codec(#[from] serde_json::Error),
    #[error("cache I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheStats {
    pub entry_count: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachePruneStats {
    pub removed_entries: u64,
    pub remaining_bytes: u64,
}

/// Optional owner-only local BLAKE3-keyed extraction cache backed by SQLite.
pub struct ExtractionCache {
    conn: Mutex<Connection>,
    max_bytes: u64,
    ttl_seconds: u64,
}

impl ExtractionCache {
    pub fn open(config: &CacheConfig) -> Result<Self, CacheError> {
        let dir = config.dir.clone().unwrap_or_else(default_cache_dir);
        std::fs::create_dir_all(&dir)?;
        set_owner_only_dir(&dir)?;

        let db_path = dir.join("cache_v1.sqlite3");
        let conn = Connection::open(&db_path)?;
        set_owner_only_file(&db_path)?;

        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS entries (
                cache_key TEXT PRIMARY KEY NOT NULL,
                payload_json BLOB NOT NULL,
                size_bytes INTEGER NOT NULL,
                created_at INTEGER NOT NULL,
                last_accessed_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_entries_lru ON entries(last_accessed_at ASC);",
        )?;

        Ok(Self {
            conn: Mutex::new(conn),
            max_bytes: config.max_bytes.max(1),
            ttl_seconds: config.ttl_seconds,
        })
    }

    pub fn compute_key(
        input_sha256: &str,
        options: &ExtractOptions,
        registry_digest: &str,
        policy_hash: &str,
        schema_version: &str,
        tenant_scope: Option<&str>,
    ) -> String {
        let mut opts_canon = options.clone();
        opts_canon.include_operational = false;
        let opts_json = serde_json::to_vec(&opts_canon).unwrap_or_default();

        let mut h = blake3::Hasher::new();
        h.update(b"bp-cache-v1\0");
        h.update(input_sha256.as_bytes());
        h.update(b"\0");
        h.update(&opts_json);
        h.update(b"\0");
        h.update(registry_digest.as_bytes());
        h.update(b"\0");
        h.update(policy_hash.as_bytes());
        h.update(b"\0");
        h.update(schema_version.as_bytes());
        h.update(b"\0");
        if let Some(t) = tenant_scope {
            h.update(t.as_bytes());
        }
        h.finalize().to_hex().to_string()
    }

    pub fn get(&self, key: &str, now_epoch_secs: u64) -> Result<Option<Extraction>, CacheError> {
        let conn = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        let row: Option<(Vec<u8>, i64)> = conn
            .query_row(
                "SELECT payload_json, created_at FROM entries WHERE cache_key = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let Some((blob, created_at)) = row else {
            return Ok(None);
        };

        let created = u64::try_from(created_at).unwrap_or(0);
        if self.ttl_seconds > 0 && now_epoch_secs.saturating_sub(created) > self.ttl_seconds {
            let _ = conn.execute("DELETE FROM entries WHERE cache_key = ?1", params![key]);
            return Ok(None);
        }

        let ext: Extraction = serde_json::from_slice(&blob)?;
        if matches!(ext.completeness, Completeness::Failed { .. }) {
            let _ = conn.execute("DELETE FROM entries WHERE cache_key = ?1", params![key]);
            return Ok(None);
        }

        let _ = conn.execute(
            "UPDATE entries SET last_accessed_at = ?2 WHERE cache_key = ?1",
            params![key, i64::try_from(now_epoch_secs).unwrap_or(i64::MAX)],
        );
        Ok(Some(ext))
    }

    pub fn put(
        &self,
        key: &str,
        extraction: &Extraction,
        now_epoch_secs: u64,
    ) -> Result<(), CacheError> {
        // Never cache failed jobs as success.
        if matches!(extraction.completeness, Completeness::Failed { .. }) {
            return Ok(());
        }

        let mut canonical = extraction.clone();
        canonical.operational = None;
        let payload = serde_json::to_vec(&canonical)?;
        let size = payload.len() as u64;
        if size > self.max_bytes {
            return Ok(());
        }

        let now_i64 = i64::try_from(now_epoch_secs).unwrap_or(i64::MAX);
        let size_i64 = i64::try_from(size).unwrap_or(i64::MAX);

        let mut conn = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO entries (cache_key, payload_json, size_bytes, created_at, last_accessed_at)
             VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(cache_key) DO UPDATE SET
               payload_json = excluded.payload_json,
               size_bytes = excluded.size_bytes,
               created_at = excluded.created_at,
               last_accessed_at = excluded.last_accessed_at",
            params![key, payload, size_i64, now_i64],
        )?;
        enforce_lru_tx(&tx, self.max_bytes, self.ttl_seconds, now_epoch_secs)?;
        tx.commit()?;
        Ok(())
    }

    pub fn prune(
        &self,
        max_bytes: u64,
        now_epoch_secs: u64,
    ) -> Result<CachePruneStats, CacheError> {
        let mut conn = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        let tx = conn.transaction()?;
        let removed_entries = enforce_lru_tx(&tx, max_bytes, self.ttl_seconds, now_epoch_secs)?;
        let remaining: i64 = tx.query_row(
            "SELECT COALESCE(SUM(size_bytes), 0) FROM entries",
            [],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(CachePruneStats {
            removed_entries,
            remaining_bytes: u64::try_from(remaining).unwrap_or(0),
        })
    }

    pub fn purge(&self) -> Result<u64, CacheError> {
        let conn = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        let n = conn.execute("DELETE FROM entries", [])?;
        Ok(n as u64)
    }

    pub fn stats(&self) -> Result<CacheStats, CacheError> {
        let conn = self.conn.lock().unwrap_or_else(|p| p.into_inner());
        let (cnt, bytes): (i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM entries",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(CacheStats {
            entry_count: u64::try_from(cnt).unwrap_or(0),
            total_bytes: u64::try_from(bytes).unwrap_or(0),
        })
    }
}

pub fn current_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn default_cache_dir() -> PathBuf {
    #[cfg(unix)]
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
        return PathBuf::from(xdg).join("boundparse");
    }
    #[cfg(unix)]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".cache").join("boundparse");
    }
    std::env::temp_dir().join("boundparse-cache")
}

fn enforce_lru_tx(
    tx: &rusqlite::Transaction<'_>,
    max_bytes: u64,
    ttl_seconds: u64,
    now_epoch_secs: u64,
) -> Result<u64, CacheError> {
    let mut removed = 0u64;
    if ttl_seconds > 0 {
        let cutoff = i64::try_from(now_epoch_secs.saturating_sub(ttl_seconds)).unwrap_or(0);
        removed += tx.execute("DELETE FROM entries WHERE created_at < ?1", params![cutoff])? as u64;
    }

    let mut total: i64 = tx.query_row(
        "SELECT COALESCE(SUM(size_bytes), 0) FROM entries",
        [],
        |r| r.get(0),
    )?;
    let cap_i64 = i64::try_from(max_bytes).unwrap_or(i64::MAX);
    if total > cap_i64 {
        let mut stmt =
            tx.prepare("SELECT cache_key, size_bytes FROM entries ORDER BY last_accessed_at ASC")?;
        let candidates: Vec<(String, i64)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);

        for (k, sz) in candidates {
            if total <= cap_i64 {
                break;
            }
            tx.execute("DELETE FROM entries WHERE cache_key = ?1", params![k])?;
            total -= sz;
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(unix)]
fn set_owner_only_dir(path: &Path) -> Result<(), CacheError> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_owner_only_dir(_path: &Path) -> Result<(), CacheError> {
    Ok(())
}

#[cfg(unix)]
fn set_owner_only_file(path: &Path) -> Result<(), CacheError> {
    use std::os::unix::fs::PermissionsExt;
    if path.exists() {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_owner_only_file(_path: &Path) -> Result<(), CacheError> {
    Ok(())
}
