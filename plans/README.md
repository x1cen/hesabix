# Implementation Plans — Hesabix v2 (Pure Rust Rewrite of Arc)

Generated following the `shadcn/improve` handoff plan methodology on `2026-12-18` (at commit `f55ac93`).
Every plan is self-contained for a zero-context executor model with explicit verification gates, hard scope boundaries, and STOP conditions.

**Status**: **Full Wave 1–6 implementation complete (`001`–`012` ALL `DONE`, including standalone `hesabix-migrate` CLI in Plan `009`)**. Verified across `273` route paths (`386` HTTP method handlers), PostgreSQL migrations `0001..0015` (`FORCE RLS`), encrypted SQLCipher `0001..0003`, `ADR-014` plugin runtime (`16` compiled manifests), GPUI 0.3 desktop (`--features desktop-ui`), Kotlin Compose Android JNI bridge, and self-hosted Web Portal. See [../docs/PARITY_AUDIT.md](../docs/PARITY_AUDIT.md) and [../docs/SECURITY_AUDIT_PREBETA.md](../docs/SECURITY_AUDIT_PREBETA.md).

## Execution order & status

| Plan | Title | Wave | Priority | Effort | Risk | Depends on | Status |
|---|---|---|---|---|---|---|---|
| [001](001-workspace-scaffold-and-ci-foundation.md) | Scaffold pure-Rust Cargo workspace, lints, policy files, and baseline CI | 0 | P1 | S | LOW | — | DONE |
| [002](002-domain-core-money-jalali-and-ledger.md) | Implement pure domain core (`hesabix-core`) and v2 wire DTOs (`hesabix-proto`) | 0 | P1 | L | HIGH | 001 | DONE |
| [003](003-postgres-v2-schema-rls-and-storage.md) | Implement PostgreSQL v2 schema, RLS, and storage (`hesabix-db-pg`) | 1 | P1 | L | HIGH | 002 | DONE |
| [004](004-auth-rbac-security-and-egress.md) | Implement auth, RBAC `TenantContext`, firewall, and SSRF-safe egress (`hesabix-auth`) | 1 | P1 | M | HIGH | 003 | DONE |
| [005](005-axum-v2-core-accounting-api.md) | Implement Axum 0.8 Core Accounting API v2 and sync server (`hesabix-server`) | 1 | P1 | L | HIGH | 004 | DONE |
| [006](006-encrypted-local-sqlite-and-sync-engine.md) | Implement encrypted SQLCipher DB (`hesabix-local-db`) and sync engine (`hesabix-sync`) | 2 | P1 | L | HIGH | 002, 005 | DONE |
| [007](007-pure-rust-ui-shell-rtl-and-offline-ux.md) | Build pure-Rust Dioxus 0.7 UI shell, Persian RTL, Jalali picker & offline UX (`hesabix-app`) | 2 | P1 | M | HIGH | 006 | DONE |
| [008](008-core-accounting-ui-screens.md) | Implement Core Accounting Pre-Beta screens in `hesabix-app` | 2 | P1 | L | MED | 007 | DONE |
| [009](009-legacy-postgres-migration-tool.md) | Build legacy `hesabix/arc` PostgreSQL migration CLI (`hesabix-migrate`) | 1 | P2 | L | HIGH | 003, 004 | DONE |
| [010](010-github-actions-cross-platform-release.md) | Build GitHub Actions cross-platform release & pre-beta packaging pipeline | 2 | P1 | M | HIGH | 001, 005, 008 | DONE |
| [011](011-security-hardening-and-audit-gate.md) | Pre-beta security hardening & audit gate (`THREAT-MODEL.md` verification) | 2 | P1 | M | HIGH | 008, 010 | DONE |
| [012](012-post-prebeta-plugin-waves-roadmap.md) | Design `hesabix-plugin-sdk` and Wave 3–6 post-pre-beta plugin roadmap | 3–6 | P2 | M | MED | 005, 008 | DONE |

Status values: `TODO` | `IN PROGRESS` | `DONE` | `BLOCKED (reason)` | `REJECTED (rationale)`.

## Dependency graph

```mermaid
flowchart LR
  P001["001 Workspace & CI"] --> P002["002 Core & Proto"]
  P002 --> P003["003 Postgres v2 & RLS"]
  P003 --> P004["004 Auth & Egress"]
  P004 --> P005["005 Axum API & Sync"]
  P004 --> P009["009 Legacy Migrator"]
  P002 --> P006["006 SQLCipher & Sync"]
  P005 --> P006
  P006 --> P007["007 Dioxus RTL Shell"]
  P007 --> P008["008 Core UI Screens"]
  P005 --> P010["010 Release CI"]
  P008 --> P010
  P009 --> P010
  P010 --> P011["011 Security Audit Gate"]
  P005 --> P012["012 Plugin SDK (W3-W6)"]
  P008 --> P012
```

Parallelism opportunities:
- `009` (`hesabix-migrate`) can run in parallel with `005`–`008` once `003` and `004` are done.
- `012` (`hesabix-plugin-sdk` & Wave 3–6 briefs) can run in parallel with `010`–`011`.

## Approaches considered and rejected

- **Flutter UI + Rust FFI offline engine**: rejected in favor of a 100% pure-Rust stack (`ADR-001`, `ADR-002`).
- **Dioxus 0.7 Native (Blitz/WGPU) renderer for pre-beta**: rejected due to immature Arabic/Persian shaping and BiDi input support; Wry/System WebView selected instead (`ADR-002`, `R-20`).
- **Slint as primary UI framework**: rejected for pre-beta because automatic RTL layout mirroring requires extra manual bindings and IME testing (`rust/research/ui-framework.md`).
- **Tauri v2 + WASM frontend**: kept solely as the documented fallback if Dioxus `dx bundle --platform android` blocks SQLCipher CI (`ADR-002`).
- **Naive Last-Write-Wins (LWW) offline sync**: rejected because LWW silently overwrites posted invoices, destroys legal sequential numbering, and breaks double-entry balance (`ADR-007`).
- **v1 wire/schema compatibility & FastAPI strangler-fig proxy**: rejected in favor of greenfield `/api/v2/*` UUIDv7 + HLC schema paired with `hesabix-migrate` (`ADR-003`, `ADR-011`).
- **Pre-flight DNS check (`getaddrinfo`) for SSRF protection**: rejected due to DNS-rebinding TOCTOU; replaced with connect-time `PinnedPublicResolver` (`ADR-009`, `R-12`).
- **Plaintext SQLite fallback when OS keyring is absent**: rejected; headless Linux uses mandatory Argon2id local passphrase (`ADR-006`, `R-15`).
- **Floating-point (`f64` / SQLite `REAL`) math**: rejected across all financial, quantity, tax, and FX logic (`ADR-005`, `R-01`).
