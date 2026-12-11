# BoundParse Security Policy & Coordinated Disclosure

## Reporting a Vulnerability
Do NOT open public GitHub issues for suspected security vulnerabilities (sandbox escapes, decompression bombs bypassing limits, XXE/entity expansion, XSS in the local console, auth bypass, or memory-safety bugs).

- **Security Contact:** `security@boundparse.dev` (coordinated disclosure via GitHub Security Advisories; signed release manifests verify release artifacts)
- **Expected Acknowledgment:** Within 48 hours
- **Coordinated Disclosure Window:** 90 days from confirmed reproduction, or earlier if an active exploit exists

## Scope
In-scope security vulnerabilities include:
1. A document bypassing declared resource limits (`input_bytes`, `decompressed_bytes`, `expansion_ratio`, `scratch_bytes`, `wall_time_ms`) in `worker` or `supervisor`.
2. A document escaping Linux hardened isolation (`namespaces`, `Landlock`, `seccomp`, `RLIMIT`) to read host files, open network sockets, or persist across jobs.
3. Unescaped/active HTML, JS, or formula injection escaping safe console rendering, CommonMark Markdown, HTML, or CSV-neutralized outputs.
4. HTTP API authentication bypass, CSRF on loopback console, or caller-controlled parser/filesystem/URL override.

Out-of-scope:
- Crashes or resource exhaustion when the caller explicitly runs `InProcessTrusted` mode (`--trusted-in-process`).
- Independent third-party security audit claims (none claimed until conducted).
