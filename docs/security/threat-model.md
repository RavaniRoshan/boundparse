# BoundParse Threat Model & Security Boundaries

- **Version:** 1.0 (M0 Baseline)
- **Status:** Self-reviewed at M0; independent third-party audit NOT yet performed.

## 1. Assets to Protect
1. **Host filesystem & credentials:** operator home files, SSH keys, cloud credentials, environment secrets, `/etc/passwd`, `/etc/shadow`, host `/tmp` outside isolated worker scratch.
2. **Host network & internal control planes:** cloud metadata endpoints (`169.254.169.254`), internal microservices, loopback services.
3. **Host CPU, RAM, and disk availability:** bounded queue, worker count, RAM, scratch disk, and request latency under hostile document floods.
4. **Cross-tenant confidentiality & integrity:** zero state leakage across worker jobs, zero cross-tenant cache hits, deterministic results, zero unescaped output injection in console/HTML/Markdown/CSV exports.
5. **Operator policy integrity:** untrusted callers or documents MUST NOT weaken limits, select arbitrary filesystem paths, enable per-request parser plugins, or supply remote URLs.

## 2. Actors & Trust Levels
- **Untrusted Document Producer:** crafts arbitrary bytes (polyglots, zip bombs, XXE, corrupted PDFs, deep JSON/XML, symlinks, macro payloads, XSS HTML, formula CSV).
- **Untrusted HTTP / Local Console Caller:** submits uploads over network or loopback browser (subject to body limits, auth, CSRF/Origin checks, queue backpressure).
- **Operator / Host Admin:** owns TOML configuration, bearer tokens, policy ceilings, and system service deployment (`trusted configuration`).
- **Supervisor Process (`boundparse` / `boundparse-server`):** trusted admission control, single-pass spooler, scheduler, watchdog, IPC validator. Never executes untrusted parsers directly in untrusted mode.
- **Disposable Worker Process (`boundparse-worker`):** untrusted execution plane holding format adapters. Strictly confined; process crash or kill is expected and recoverable.

## 3. Trust Boundaries & STRIDE Analysis

| Boundary | Threat (STRIDE) | Concrete Abuse Case | Mitigation |
| :--- | :--- | :--- | :--- |
| Caller -> HTTP / CLI Spool | **D**oS, **T**ampering, **E**levation | Spoofed `Content-Length`, path traversal in `X-Filename`, oversized upload, slowloris, unauthenticated non-loopback access | Auth checked BEFORE body spool; constant-time bearer comparison; single-pass bounded spool (`64 MiB` default) hashing SHA-256; filename treated strictly as display data (`sanitized_name` + base64 raw); strict request header/body timeouts |
| Browser -> Local Console / API | **S**poofing, **E**levation (CSRF / XSS) | Cross-origin loopback POST from malicious web tab; stored XSS from extracted HTML/metadata/filename | Loopback `Origin`/`Host` + CSRF checks; no `localStorage` tokens; strict CSP (`default-src 'self'`, `frame-ancestors 'none'`); all document content escaped via DOM text nodes (`textContent`), never `innerHTML` |
| Supervisor <-> Worker IPC | **T**ampering, **D**oS | Compromised worker sends 2 GiB JSON frame, out-of-order chunks, cyclic `Block.children` graph, or host path in result | Length-prefixed binary/JSON framing capped at `1 MiB`/frame and `20 MiB`/stream checked BEFORE allocation; handshake version check; supervisor validates acyclic `Document` DAG + schema invariants before publication |
| Worker -> Host OS | **I**nfo Disclosure, **E**levation, **D**oS | Malicious PDF/ZIP/XML attempts `open("/etc/passwd")`, `socket()`, `fork()`, `/tmp` exhaustion, or memory OOM | Linux hardened profile: scrubbed env/FDs, dedicated scratch dir, read-only input FD/bind, user+net+pid+mnt namespaces, `PR_SET_NO_NEW_PRIVS`, Landlock filesystem ruleset, seccomp-bpf syscall allowlist, `RLIMIT_*`, cgroup v2 when delegated (fail-closed if required control unavailable), supervisor wall-clock watchdog + process-tree kill |
| Parser Adapters -> Untrusted Bytes | **D**oS, **I**nfo Disclosure, **T**ampering | Zip bomb (1000:1), zip central dir forged uncompressed size, symlink/path traversal (`../../`), XXE `<!ENTITY>`, deep recursion (`[[[...`), sparse XLSX (`XFD1048576`) | Checked `Budget::consume` on actual decompressed bytes; central directory bounds vs actual read bytes; zero host filesystem unpacking; DTD/entities/XInclude disabled; depth/node/cell/pixel caps; zero `unwrap()` on external data |
| Extracted Output -> Downstream Consumers | **T**ampering (Output Injection) | CSV `=cmd\|...` formula execution; Markdown active `<script>` or link breakout; prompt/terminal control chars | CSV export neutralizes `= + - @ \t \r` cells by default; Markdown escapes syntax & strips/escapes active HTML; terminal/logs sanitize control bytes |

## 4. Platform Enforcement Capability Matrix (Verified at M0)

> Filled from real kernel/OS probes executed on this host (`Linux 6.18.58.1-microsoft-standard-WSL2 x86_64`) and cross-compilation probes; runtime `boundparse doctor` dynamically probes the active host at startup and refuses hardened mode (`exit 8` / HTTP `503`) if any required control is unavailable.

| Control | Linux (Hardened Server) | Linux (WSL2 Non-Systemd Unprivileged Probe) | Windows | macOS |
| :--- | :--- | :--- | :--- | :--- |
| Scrubbed env & inherited FDs | Enforced | Enforced | Enforced | Enforced |
| Dedicated scratch quota & read-only input FD | Enforced | Enforced | Cooperative (temp dir) | Cooperative |
| Wall-clock watchdog + process-tree kill | Enforced | Enforced (`killpg` / PID ns) | Enforced (Job Object `KILL_ON_JOB_CLOSE`) | Enforced (`killpg`) |
| Network isolation | Enforced (`CLONE_NEWNET` + seccomp) | Enforced (`unshare --net` + seccomp) | Unavailable (needs firewall/AppContainer) | Cooperative / Seatbelt deprecated |
| Filesystem jail | Enforced (mnt ns + `pivot_root` + Landlock ABI 7) | Enforced (mnt ns + Landlock ABI 7) | Unavailable (weaker desktop mode) | Unavailable / weaker |
| Syscall filter | Enforced (seccomp-bpf + `NO_NEW_PRIVS`) | Enforced (seccomp-bpf + `NO_NEW_PRIVS`) | N/A | N/A |
| Process memory hard cap | Enforced (cgroup v2 `memory.max` when delegated + `RLIMIT_AS`/`DATA`) | **Cgroup v2 Unavailable** (`Permission denied` on `/sys/fs/cgroup/non-systemd`); `RLIMIT_AS` + cooperative byte cap enforced | Enforced (Job Object `ProcessMemoryLimit` — API cross-checked; runtime untested on Linux host) | `RLIMIT` / cooperative |

## 5. Residual Risks & Honest Boundaries
- Hardened server mode on Linux **fails closed** when required controls (such as writable delegated cgroup v2 or user namespaces/seccomp/Landlock) are absent, unless operator runs explicit local/desktop `standard` isolation profile (`--allow-weak-isolation` / loopback dev mode).
- Windows and macOS desktop isolation provide process containment + memory/time termination (Job Objects / RLIMITs + watchdog) rather than full Linux kernel namespace + seccomp + Landlock confinement; docs and `capabilities` endpoint explicitly report those controls as weaker/cooperative until tested natively.
- No claim of independent third-party security audit until conducted.
