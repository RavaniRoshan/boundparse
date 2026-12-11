# ADR-0004: Process Isolation, OS Sandboxing, and Resource Policy

- **Status:** Accepted
- **Date:** 2026-12-11
- **Context:** Section 4 & Section 7 require isolated worker execution, enforceable OS limits on supported Linux, fail-closed server hardened mode, Windows/macOS child isolation with honest capability reporting, and checked cooperative budget accounting.

## M0 Host Capability Probes (Verified 2026-12-11 on Linux 6.18.58.1 WSL2 x86_64)
- `unshare --user --net --pid --fork --mount-proc`: **Available** (exit 0).
- `Landlock`: **ABI v7** supported; verified `landlock 0.4.8` (`ABI::V5`) `restrict_self()` denies canary file outside scratch (`canary_denied=true`, `scratch_ok=true`).
- `Seccomp-bpf` + `PR_SET_NO_NEW_PRIVS`: **Available**; verified `seccompiler 0.5.0` filter returns `EPERM` on `socket(41)` and `connect(42)` (`net_denied=true`).
- `cgroup v2`: Mounted at `/sys/fs/cgroup`, **HOWEVER** `/sys/fs/cgroup/non-systemd` is **not writable by uid 1000** (`Permission denied`).
- `windows-sys 0.101.0` Job Objects (`CreateJobObjectW`, `SetInformationJobObject`, `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, `JOB_OBJECT_LIMIT_PROCESS_MEMORY`): cross-compiles cleanly on `x86_64-pc-windows-msvc` (runtime behavior requires native Windows runner verification).

## Decision
1. **Two Isolation Tiers + Explicit Trusted Mode:**
   - `IsolationProfile::Hardened` (required for public/untrusted Linux server deployments): requires scrubbed env/FDs, dedicated scratch quota, user/net/pid/mnt namespaces (or `unshare`), `PR_SET_NO_NEW_PRIVS`, Landlock filesystem confinement, seccomp-bpf syscall allowlist, `RLIMIT_*`, wall-clock watchdog + tree kill, **and** writable cgroup v2 memory subtree when required. **Fails closed (`exit 8` / HTTP `503`)** if any required control is unavailable on the host.
   - `IsolationProfile::Standard` (default for local CLI & desktop/non-delegated hosts): isolated per-job child worker (`boundparse-worker`), scrubbed env/FDs, dedicated bounded scratch dir, `RLIMIT_AS`/`FSIZE`/`NOFILE`/`CPU`, Landlock + seccomp-bpf + `PR_SET_NO_NEW_PRIVS` + net/user namespace on Linux (best-effort where permitted), Job Object (`KILL_ON_JOB_CLOSE`, `PROCESS_MEMORY`) on Windows, `RLIMIT` + process group watchdog on macOS. Truthfully records each control as `Enforced`, `Cooperative`, or `Unavailable` in `CapabilityMatrix` and `OperationalEnvelope`.
   - `IsolationProfile::InProcessTrusted` (SDK/CLI `--trusted-in-process` opt-in only): documented warning; never permitted in untrusted server endpoints.
2. **Per-Job Disposable Workers by Default:** Spawn a fresh worker per job by default; pooled workers remain strictly optional and gated on explicit max-jobs and RSS recycling verification.
3. **Checked Cooperative Budgets:** Every parser consumes `Budget::consume(BudgetKind, n)` and `checkpoint()` before allocations or decompression loops, matching Section 7 default ceilings (64 MiB input, 256 MiB decompressed, 100:1 expansion ratio after 1 MiB, depth 5 / 256 embedded, 16 MiB UTF-8 / 100k blocks, 128 depth / 1M XML/JSON nodes, 10k archive entries, 500 PDF pages / 250k objects, 40M image pixels, 1M spreadsheet cells, 30s wall time, 512 MiB worker cap, 128 MiB scratch, 1 MiB IPC frame / 20 MiB stream).
