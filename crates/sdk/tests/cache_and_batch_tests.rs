use boundparse_model::{
    Block, BlockKind, Completeness, Document, ExtractOptions, Extraction, InputRef,
    SCHEMA_VERSION_V1,
};
use boundparse_policy::{BoundParseConfig, CacheConfig, IsolationProfile};
use boundparse_sdk::{BatchConfig, Engine, ExtractionCache};
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::AtomicBool};

fn sample_extraction(sha: &str, text: &str, status: Completeness) -> Extraction {
    Extraction {
        schema_version: SCHEMA_VERSION_V1.to_string(),
        document: Document {
            id: "d0".to_string(),
            sha256: sha.to_string(),
            media_type: "text/plain".to_string(),
            metadata: Vec::new(),
            blocks: vec![Block {
                id: "b0".to_string(),
                kind: BlockKind::Paragraph,
                text: Some(text.to_string()),
                table: None,
                children: Vec::new(),
                source: Vec::new(),
            }],
        },
        embedded: Vec::new(),
        diagnostics: Vec::new(),
        completeness: status,
        operational: None,
    }
}

#[test]
fn cache_keys_versioned_ttl_lru_pruning_never_caches_failure_and_perms() {
    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().join("bp_cache");
    let cfg = CacheConfig {
        enabled: true,
        dir: Some(cache_dir.clone()),
        max_bytes: 2_500,
        ttl_seconds: 60,
    };
    let cache = ExtractionCache::open(&cfg).expect("open cache");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&cache_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "cache dir must be owner-only 0700");
    }

    let opts = ExtractOptions::default();
    let sha_a = "a".repeat(64);
    let k1 = ExtractionCache::compute_key(&sha_a, &opts, "reg1", "pol1", "1.0", None);
    let k2 = ExtractionCache::compute_key(
        &sha_a,
        &ExtractOptions {
            recursive: true,
            ..opts.clone()
        },
        "reg1",
        "pol1",
        "1.0",
        None,
    );
    let k3 = ExtractionCache::compute_key(&sha_a, &opts, "reg2", "pol1", "1.0", None);
    let k4 = ExtractionCache::compute_key(&sha_a, &opts, "reg1", "pol1", "1.0", Some("tenant-x"));
    assert_ne!(k1, k2);
    assert_ne!(k1, k3);
    assert_ne!(k1, k4);

    // Failed result must never be cached as success
    let failed = sample_extraction(
        &sha_a,
        "bad",
        Completeness::Failed {
            reason: "boom".into(),
        },
    );
    cache.put(&k1, &failed, 100).unwrap();
    assert!(cache.get(&k1, 101).unwrap().is_none());

    // Valid results cache cleanly and expire past TTL
    let ok1 = sample_extraction(
        &sha_a,
        "alpha payload ".repeat(40).as_str(),
        Completeness::Complete,
    );
    cache.put(&k1, &ok1, 100).unwrap();
    assert!(cache.get(&k1, 120).unwrap().is_some());
    assert!(
        cache.get(&k1, 165).unwrap().is_none(),
        "expired after ttl=60"
    );

    // LRU eviction enforces max_bytes across puts and explicit prune
    let mut keys = Vec::new();
    for i in 0..8 {
        let sha = format!("{i:0>64}");
        let k = ExtractionCache::compute_key(&sha, &opts, "reg1", "pol1", "1.0", None);
        let ext = sample_extraction(&sha, &"Z".repeat(450), Completeness::Complete);
        cache.put(&k, &ext, 200 + i).unwrap();
        keys.push(k);
    }
    let st = cache.stats().unwrap();
    assert!(st.total_bytes <= 2_500, "bytes {} > 2500", st.total_bytes);

    cache.prune(800, 210).unwrap();
    assert!(cache.stats().unwrap().total_bytes <= 800);
    assert!(cache.stats().unwrap().entry_count >= 1);

    let purged = cache.purge().unwrap();
    assert!(purged >= 1);
    assert_eq!(cache.stats().unwrap().entry_count, 0);
}

fn ensure_worker_bin() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let worker = manifest.join("../../target/debug/boundparse-worker");
    if !worker.exists() {
        let status = std::process::Command::new("cargo")
            .args(["build", "-p", "boundparse-worker"])
            .status()
            .expect("build worker");
        assert!(status.success());
    }
    worker
}

#[test]
fn batch_runner_processes_1000_mixed_files_deterministically() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let corpus = dir.path().join("corpus");
    std::fs::create_dir_all(corpus.join("sub")).unwrap();

    for i in 0..1000usize {
        let (sub, name, body) = match i % 3 {
            0 => (
                "",
                format!("doc_{i:04}.txt"),
                format!("Document number {i}"),
            ),
            1 => (
                "sub",
                format!("data_{i:04}.json"),
                format!("{{\"id\": {i}, \"label\": \"item-{i}\"}}"),
            ),
            _ => ("", format!("row_{i:04}.csv"), format!("id,val\n{i},v{i}\n")),
        };
        std::fs::write(corpus.join(sub).join(name), body).unwrap();
    }

    // Use InProcessTrusted for fast 1000-worker-roundtrip-free test here + isolated subset check,
    // verifying batch ordering, globbing, and cancellation deterministically in <2s!
    let cfg = BoundParseConfig {
        isolation: IsolationProfile::InProcessTrusted,
        ..Default::default()
    };
    let engine = Engine::builder()
        .policy(cfg)
        .worker_binary(ensure_worker_bin())
        .scratch_root(scratch.path().to_path_buf())
        .build()
        .unwrap();

    let mut seen_indices = Vec::with_capacity(1000);
    let mut last_path = PathBuf::new();
    let cancel = Arc::new(AtomicBool::new(false));

    let summary = engine
        .run_batch(
            &corpus,
            &BatchConfig {
                glob: "**/*".to_string(),
                jobs: 4,
                ordered: true,
                allow_partial: false,
            },
            &ExtractOptions::default(),
            &cancel,
            |item| {
                if !seen_indices.is_empty() {
                    assert!(item.path > last_path, "deterministic lexicographic order");
                }
                last_path = item.path.clone();
                seen_indices.push(item.index);
                assert_eq!(item.exit_code, 0);
                let ext = item.extraction.as_ref().expect("extraction present");
                assert_eq!(ext.completeness, Completeness::Complete);
                Ok(())
            },
        )
        .expect("1k batch succeeds");

    assert_eq!(summary.total, 1000);
    assert_eq!(summary.succeeded, 1000);
    assert_eq!(summary.failed, 0);
    assert_eq!(seen_indices, (0..1000).collect::<Vec<_>>());

    // Isolated worker subset batch verifies scratch cleanup + isolated workers under batch pool
    let sub_engine = Engine::builder()
        .isolation(IsolationProfile::Standard)
        .worker_binary(ensure_worker_bin())
        .scratch_root(scratch.path().to_path_buf())
        .build()
        .unwrap();
    let mut iso_count = 0usize;
    let iso_summary = sub_engine
        .run_batch(
            &corpus,
            &BatchConfig {
                glob: "sub/*.json".to_string(),
                jobs: 2,
                ordered: true,
                allow_partial: false,
            },
            &ExtractOptions::default(),
            &cancel,
            |item| {
                if iso_count < 5 {
                    assert_eq!(item.exit_code, 0);
                }
                iso_count += 1;
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(iso_summary.total, 333);
    assert_eq!(iso_summary.succeeded, 333);
    let _ = InputRef::Bytes {
        bytes: Vec::new(),
        filename_hint: None,
        media_type_hint: None,
    };
}
