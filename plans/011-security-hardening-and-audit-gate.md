# Plan 011: Pre-Beta Security Hardening & Audit Gate (`THREAT-MODEL.md` Verification)

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- THREAT-MODEL.md crates/ .github/workflows/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P1
- **Effort**: M
- **Risk**: HIGH
- **Depends on**: plans/008-core-accounting-ui-screens.md, plans/009-legacy-postgres-migration-tool.md, plans/010-github-actions-cross-platform-release.md
- **Category**: security
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

Before tagging `v0.1.0-beta.1`, Hesabix v2 must pass a structured security audit following Cloudflare's `security-audit-skill` methodology (unit review, entry-point tenant-isolation pass, lifecycle pass, dependency/OSV check, and mobile/desktop packaging verification) proving that every global invariant `G1`–`G8` and surface invariant in `THREAT-MODEL.md` holds in real code and real CI artifacts — not just on paper.

## Current state

- Plans `001`–`010` are complete (`hesabix-server`, `hesabix-local-db`, `hesabix-sync`, `hesabix-app`, `hesabix-migrate`, `.github/workflows/*`).
- Authoritative checklist: `THREAT-MODEL.md` (`S1`–`S8`, `G1`–`G8`, `V1`–`V4`).
- Note from `cloudflare/security-audit-skill`: any control depending on external/CI/packaging state (`allowBackup="false"` in merged APK, 16KB ELF alignment, GitHub tag protection rules, `release` environment approvals) stays `needs_validation` until verified on the real artifact/config!

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Full tests | `TEST_DATABASE_URL=... cargo test --workspace` | all pass |
| Strict lint | `cargo clippy --workspace --all-targets -- -D warnings` | exit 0 |
| Advisory scan | `cargo audit` | 0 unpatched vulnerabilities |
| License/source scan | `cargo deny check` | exit 0 |
| Unsafe/panic scan | `grep -rnE '\bunsafe\b|unwrap\(\)|expect\(|panic!\(' crates/*/src` | only documented `// SAFETY:` or `// INFALLIBLE:` |

## Scope

**In scope**:
- `docs/SECURITY_AUDIT_PREBETA.md` (final audit report with finding verdicts `confirmed | needs_validation | clean`, attack paths, evidence commands, and artifact checks)
- Small targeted security fixes directly required by findings discovered during this audit (each paired with a regression test)
- `plans/README.md` (status row for 011 only)

**Out of scope**:
- New feature work or Wave 3–6 plugin development (Plan 012)
- Weakening `THREAT-MODEL.md` invariants to pass the gate (never weaken an invariant without explicit owner ADR sign-off!)

## Git workflow

- Branch: `sec/011-prebeta-audit-gate`
- Conventional commits (`fix(security): ...`, `docs(security): record pre-beta audit report`); do NOT push unless instructed.

## Steps

### Step 1: Run automated static, dependency, and hygiene scans

Run `cargo clippy --workspace --all-targets -- -D warnings`, `cargo audit` (pay special attention to `libsqlite3-sys`/`sqlcipher-src`, `openssl-src`, `rustls`, `axum`, `jsonwebtoken`/Ed25519 crate), `cargo deny check`, `grep` checks for `f32`/`f64` in financial crates, `dangerous_inner_html`, `REAL` in SQLite schema, `unsafe`, `unwrap()`, and unpinned GitHub Actions.

**Verify**: all commands run and outputs captured verbatim in `docs/SECURITY_AUDIT_PREBETA.md`.

### Step 2: Execute Cloudflare Entry-Point & Lifecycle Passes (use independent fresh reviewer agent)

Spawn a fresh read-only review pass against `THREAT-MODEL.md` covering:
- **Entry-point tenant-isolation pass (`S1`, `S2`, `S3`)**: enumerate every route in `crates/hesabix-server/src/routes/**` and verify presence of `Tenant(ctx)` + `TenantTx` (flagging any outlier route missing auth/tenant/permission checks, plus SSE `/sync/events` expiry re-checks).
- **Lifecycle pass (`S1`, `S3`, `S4`)**: trace session tokens, refresh-token reuse revocation, MCP API keys, `membership_expires_at` expiry, soft-deleted businesses, `sync_conflicts` retention, and `wipe_business_vault` deleting `.db`/`.db-wal`/`.db-shm` + keystore DEK.
- **Desktop/Mobile & Local IPC pass (`S4`, `S5`)**: inspect `PRAGMA key` ordering on every connection constructor, WebView origin lockdown, URL launcher allowlist, CSV/PDF export filename sanitization, and merged Android manifest.
- **Egress & Supply-Chain pass (`S6`, `S8`)**: inspect `PinnedPublicResolver` IPv4-mapped IPv6/CGNAT/redirect handling and `.github/workflows/*.yml` for secret/injection risks.

**Verify**: every `S1`–`S8` surface and `G1`–`G8` invariant has an explicit row in `docs/SECURITY_AUDIT_PREBETA.md` (`PASS`, `FIXED`, or `needs_validation`).

### Step 3: Run property & adversarial tests across accounting and sync

Execute extended `proptest` / fuzz checks (`PROPTEST_CASES=10000`) for `ledger_props`, `egress_ssrf`, `sync_protocol` (replayed outbox ops, out-of-order batches, clock-skew year 2099), and cross-tenant HTTP suite.

**Verify**: `PROPTEST_CASES=10000 cargo test -p hesabix-core --test ledger_props && TEST_DATABASE_URL=... cargo test -p hesabix-server --test cross_tenant_http --test sync_protocol` → all pass.

### Step 4: Fix confirmed findings, re-verify, and record pre-beta sign-off

Fix every `critical`/`high`/`medium` confirmed issue with a regression test (if any fix alters architecture or touches >3 crates, STOP and hand back for a dedicated plan). Record any unobservable deployment items (`release` env reviewers, tag rulesets, live TLS headers) under **Owner `needs_validation` Checklist**.

**Verify**: full `cargo test --workspace` + `cargo clippy` + `cargo audit` + `cargo deny check` exit 0 after final fix.

## Test plan

- Regression tests added under the affected crate's `tests/` directory for every confirmed defect fixed in Step 4.

## Done criteria

- [ ] `docs/SECURITY_AUDIT_PREBETA.md` covers all 8 surfaces (`S1`–`S8`) and all 8 global invariants (`G1`–`G8`).
- [ ] Zero open `critical` or `high` findings.
- [ ] `cargo audit`, `cargo deny check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `TEST_DATABASE_URL=... cargo test --workspace` all exit 0.
- [ ] `plans/README.md` row `011` updated to `DONE`.

## STOP conditions

- Any unpatched `critical`/`high` RustSec advisory affects `sqlcipher-src`, `openssl-src`, `rustls`, or `axum` with no compatible upgrade.
- Audit uncovers a cross-tenant RLS bypass or ledger-balance flaw requiring architectural redesign.

## Maintenance notes

- Run Cloudflare `DIFF-REVIEW.md` mode against `THREAT-MODEL.md` on every Wave 3–6 plugin PR post-beta.
