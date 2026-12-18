# Hesabix v2 — Pure Rust Rewrite of Arc

Hesabix v2 is a greenfield, **100% pure-Rust, offline-first accounting platform** rewritten from scratch (inspired by [`hesabix/arc`](https://source.hesabix.ir/hesabix/arc)), targeting **Linux Server**, **Android**, **Windows**, and **Linux Desktop**.

> **Status**: Pre-Beta (`v0.1.0-beta.1`) Wave 0–2 workspace implemented, tested against live PostgreSQL 16 (`NOBYPASSRLS`) and bundled AES-256 **SQLCipher**, with Dioxus 0.7 Wry/WebView UI shell and SHA-pinned GitHub Actions release pipelines. Legacy migration and `bcrypt` compatibility are intentionally omitted per `ADR-015`.

## Key Architecture Highlights

- **100% Pure Rust Stack**: Axum 0.8 + SQLx 0.8 (PostgreSQL 16 with `FORCE ROW LEVEL SECURITY`) backend, paired with a **Dioxus 0.7 (Wry/System WebView)** UI (`--features desktop-ui`, zero experimental Blitz renderer) supporting Persian RTL (`dir="rtl"`), English LTR, Jalali calendar, and `MC = OFF` single-currency mode.
- **Greenfield `/api/v2/*` Architecture**: UUIDv7 primary keys, Hybrid Logical Clocks (HLC), exact `rust_decimal::Decimal` math (zero `f32`/`f64`, zero SQLite `REAL`), pure **Argon2id** + Ed25519 JWT auth, DNS-pinning SSRF egress guard, and PostgreSQL 16 Row-Level Security.
- **Accounting-Safe Offline Mode**: Per-`(user, business)` AES-256 encrypted **SQLCipher** local SQLite database (`PRAGMA key` statement #1, OS keystore abstraction with Argon2id passphrase fallback on headless Linux), ZWNJ-folded FTS5 Persian search, transactional outbox with idempotency keys, Tier 1 master merge, Tier 2 append-only financial documents with immutable provisional offline codes (`OFF-<device_short>-<seq>`) remapped to canonical sequential server codes on sync, and Conflict Review Queue.
- **Cross-Platform Pre-Beta Releases**: GitHub Actions workflows for `hesabix-server` (Linux `x86_64`/`aarch64` + multi-arch non-root GHCR image), Linux Desktop (`.deb` & `.tar.gz`), Windows Desktop (`.zip`, MSVC + vendored SQLCipher/OpenSSL), and Android native library (`arm64-v8a`, NDK r27 16 KB ELF alignment check), with SHA-pinned actions, `cargo-audit`/`cargo-deny`, CycloneDX SBOM, and provenance attestations.

## Workspace Layout

```text
crates/
├── hesabix-core/        # Pure domain: UUIDv7 IDs, HLC, Decimal math, Jalali, double-entry ledger, FIFO/LIFO/WA
├── hesabix-proto/       # Greenfield /api/v2/* & sync DTOs, ApiError, bilingual MessageKey, OpenAPI schemas
├── hesabix-auth/        # Pure Argon2id, Ed25519 JWT/refresh rotation, MCP keys, TenantContext, DNS-pinned egress
├── hesabix-db-pg/       # SQLx 0.8 PostgreSQL v2 schema, FORCE RLS, deferred balance trigger, changelog, counters
├── hesabix-server/      # Axum 0.8 REST API & sync server, firewall/rate-limit, SSE wake hints, /api/v2/plugins
├── hesabix-local-db/    # Bundled SQLCipher SQLite, WAL, DEK provider, FTS5 Persian search, secure wipe
├── hesabix-sync/        # Push-first-then-pull engine, backoff, provisional remap, conflict queue, worker
├── hesabix-app/         # Cross-platform client viewmodels, security helpers, Argon2id PIN lock & Dioxus 0.7 UI
└── hesabix-plugin-sdk/  # Post-beta static plugin traits, classification gate, sandbox boundary
```

## Build & Verify

```bash
# Lint & format
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p hesabix-app --features desktop-ui -- -D warnings

# Run tests (set TEST_OWNER_DATABASE_URL for live PostgreSQL 16 RLS/sync tests)
PROPTEST_CASES=2000 cargo test --workspace

# Run Dioxus 0.7 Wry/WebView desktop shell (requires GTK3 + WebKit2GTK 4.1 on Linux)
cargo run -p hesabix-app --features desktop-ui

# Export OpenAPI 3.1 JSON
cargo run -p hesabix-server -- --dump-openapi
```

## Documentation Index

| Area | Document |
|---|---|
| Rewrite Map (173/173 routers) | [rust/MAP.md](rust/MAP.md) |
| ADRs (`ADR-001`–`ADR-015`) | [rust/DECISIONS.md](rust/DECISIONS.md) |
| Rules (`R-01`–`R-21`) & Glossary | [rust/RULES.md](rust/RULES.md) · [rust/GLOSSARY.md](rust/GLOSSARY.md) |
| Threat Model & Pre-Beta Audit | [THREAT-MODEL.md](THREAT-MODEL.md) · [docs/SECURITY_AUDIT_PREBETA.md](docs/SECURITY_AUDIT_PREBETA.md) |
| Pre-Beta Release Runbook | [docs/RELEASE_PREBETA.md](docs/RELEASE_PREBETA.md) |
| Plans (`001`–`012`) & Wave 3–6 | [plans/README.md](plans/README.md) · [rust/HANDOFF.md](rust/HANDOFF.md) |

## License

See [LICENSE](LICENSE).
