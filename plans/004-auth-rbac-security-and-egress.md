# Plan 004: Implement Authentication, RBAC `TenantContext`, Firewall, and SSRF-Safe Egress (`hesabix-auth`)

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- crates/hesabix-auth/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P1
- **Effort**: M
- **Risk**: HIGH
- **Depends on**: plans/003-postgres-v2-schema-rls-and-storage.md
- **Category**: security
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

`hesabix-auth` protects every entry point of `hesabix-server` (`THREAT-MODEL.md` surfaces `S1` and `S6`, invariants `G2`, `G6`, `G7`). It preserves seamless login for existing `hesabix/arc` Argon2 and legacy `$2y$`/`$2a$`/`$2b$` bcrypt users while upgrading them transparently to Argon2id, enforces rotating device-bound refresh tokens with reuse-family revocation, pins MCP API keys to a single tenant, and fixes the upstream DNS-rebinding TOCTOU SSRF vulnerability in `egress_policy.py`.

## Current state

- Plans `002` and `003` provide `PermissionSet`, `membership_is_active`, `TenantTx`, and auth tables (`users`, `refresh_sessions`, `api_keys`, `businesses`, `business_permissions`, `firewall_rules`, `firewall_rate_policies`).
- Observed upstream `hesabix/arc` security rules to preserve (and fix):
  - `app/core/security.py`: Argon2 first, then legacy `bcrypt` normalizing `$2y$` -> `$2b$` and truncating UTF-8 bytes to 72 bytes. API keys prefixed `ak_live_`, stored hashed only.
  - `adapters/db/models/api_key.py`: `key_type` in `session | personal | mcp`; MCP keys pinned to a single `business_id` (never infer tenant from request input!).
  - `app/core/auth_dependency.py` & `business_membership.py`: rejects soft-deleted businesses (`deleted_at IS NOT NULL`), requires `owner_id == user_id` or `join == true` with unexpired `membership_expires_at`.
  - `app/core/egress_policy.py`: blocks loopback, private, link-local, reserved, multicast, CGNAT `100.64.0.0/10`, `0.0.0.0`, `::` — **upstream flaw**: pre-flight `getaddrinfo` allows DNS rebinding. Replace with connect-time `reqwest::dns::Resolve` pinning.
  - `app/core/firewall_middleware.py`: dynamic IP/path/method deny rules + rate-limit policies.

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Test auth + egress | `cargo test -p hesabix-auth` | all pass |
| Clippy | `cargo clippy -p hesabix-auth --all-targets -- -D warnings` | exit 0 |

## Scope

**In scope**:
- `crates/hesabix-auth/Cargo.toml`
- `crates/hesabix-auth/src/{lib,error,password,jwt,session,api_key,tenant,firewall,egress}.rs`
- `crates/hesabix-auth/tests/{password_compat,jwt_refresh_reuse,tenant_context,egress_ssrf}.rs`
- `plans/README.md` (status row for 004 only)

**Out of scope**:
- HTTP route wiring inside `hesabix-server` (Plan 005)
- OTP SMS/email provider integration (Wave 5; define an `OtpSender` trait only)

## Git workflow

- Branch: `feat/004-auth-rbac-egress`
- Conventional commits; do NOT push unless instructed.

## Steps

### Step 1: Implement `password.rs`

- Hash new passwords with `argon2` (`Argon2id`, OWASP defaults: e.g. `m=19456 KiB, t=2, p=1` or stronger config via settings) using CSPRNG salt (`OsRng`).
- `verify_and_needs_rehash(password: &SecretString, stored_hash: &str) -> Result<(bool, bool), AuthError>`:
  1. If `stored_hash.starts_with("$argon2")`, verify with `argon2` (return `(ok, false)`).
  2. If prefix is `$2y$`, `$2a$`, or `$2b$`, normalize `$2y$` -> `$2b$`, truncate UTF-8 password bytes at **72 bytes** (exact upstream match), verify with `bcrypt` in `tokio::task::spawn_blocking` (return `(ok, true)` to signal transparent Argon2id rehash!).
  3. Otherwise return `(false, false)`.
- Never log `password` or `stored_hash`.

**Verify**: `cargo test -p hesabix-auth --test password_compat` → Argon2id + `$2y$`/`$2a$`/`$2b$` + >72-byte UTF-8 test vectors all pass.

### Step 2: Implement `jwt.rs`, `session.rs`, and `api_key.rs`

- `jwt.rs`: **Ed25519 (EdDSA)** signing/verification with `kid` header lookup for key rotation, strictly pinning `Algorithm::EdDSA` (reject `none`, `HS256`, `RS256`). Access token TTL: `15 minutes`; claims: `sub`, `jti`, `sid`, `dev`, `iat`, `exp`.
- `session.rs`: Opaque 32-byte CSPRNG refresh tokens stored strictly as SHA-256 hex hashes in `refresh_sessions` with `family_id`, `device_id`, `expires_at` (`30 days`), `rotated_at`, `revoked_at`. On **reuse** of an already-rotated refresh token, immediately revoke the entire `family_id` and emit an audit event!
- `api_key.rs`: `ak_live_` (personal) and `ak_mcp_` (MCP) key generation returning `(plaintext_once, sha256_hash)`; verify with `subtle::ConstantTimeEq`. Reject expired or revoked keys.

**Verify**: `cargo test -p hesabix-auth --test jwt_refresh_reuse` → algorithm-confusion rejection, key rotation, and token-family reuse revocation all pass.

### Step 3: Implement `tenant.rs` (`TenantContext`)

Implement `resolve_tenant_context(pool, principal, requested_business_id: Option<BusinessId>, required_flag: Option<PermissionFlag>) -> Result<TenantContext, AuthError>`:
- If `principal` is an **MCP API key**, ignore/reject any `requested_business_id != Some(key.business_id)` (`R-11` — zero tenant switching!).
- Load business row; reject if missing or `deleted_at.is_some()`.
- If `business.owner_id == principal.user_id`, grant full `PermissionSet::owner()`.
- Otherwise load `business_permissions`; verify `join == true` AND `membership_is_active(expires_at, Utc::now())`.
- Check `required_flag` if specified.
- Expose `ctx.begin_tx(&pool)` returning `TenantTx` bound to `ctx.business_id`.

**Verify**: `TEST_DATABASE_URL=... cargo test -p hesabix-auth --test tenant_context` → deleted biz, expired membership, missing `join`, and MCP cross-tenant header tests all reject with `403`.

### Step 4: Implement `egress.rs` (connect-time DNS-pinning SSRF guard) and `firewall.rs`

- `egress.rs`: Implement `PinnedPublicResolver` implementing `reqwest::dns::Resolve`:
  - Reject empty/IP-literal blocked hosts immediately.
  - Validate every resolved IP (including IPv4-mapped IPv6 unmapped via `to_ipv4_mapped()`) against: `0.0.0.0/8`, `10.0.0.0/8`, `100.64.0.0/10` (CGNAT), `127.0.0.0/8`, `169.254.0.0/16` (link-local & cloud metadata), `172.16.0.0/12`, `192.168.0.0/16`, `224.0.0.0/4` (multicast), `240.0.0.0/4` (reserved), `::`, `::1`, `fc00::/7`, `fe80::/10`, `ff00::/8`.
  - Return **only** validated `SocketAddr`s so `reqwest` connects directly to the checked IP with no second DNS lookup!
  - `build_safe_client()`: `Policy::none()` redirects (or custom re-validating redirect policy), explicit connect/read timeouts, TLS via `rustls`.
- `firewall.rs`: Cached IP/CIDR + path + method deny evaluator + token-bucket rate limiter + trusted-proxy `X-Forwarded-For` parser (ignores spoofed `X-Forwarded-For` from untrusted peer IPs).

**Verify**: `cargo test -p hesabix-auth --test egress_ssrf && cargo clippy -p hesabix-auth --all-targets -- -D warnings` → exits 0.

## Test plan

- `password_compat.rs`: real bcrypt `$2y$`, `$2a$`, `$2b$` hashes (including multibyte Persian password >72 UTF-8 bytes) + Argon2id round-trip + transparent rehash flag.
- `jwt_refresh_reuse.rs`: expired JWT, `alg: "none"`, `HS256` signed with public key bytes, rotated refresh replay revoking family, wrong `device_id`.
- `tenant_context.rs`: owner access, active member, expired member (`expires_at = now - 1s`), `deleted_at IS NOT NULL`, MCP key pinning override attempt.
- `egress_ssrf.rs`: `127.0.0.1`, `::1`, `::ffff:127.0.0.1`, `::ffff:169.254.169.254`, `100.64.0.1`, `10.0.0.1`, `192.168.1.1`, `0.0.0.0`, and simulated rebinding resolver returning private IP.

## Done criteria

- [ ] All 4 integration test suites pass.
- [ ] Zero `password`/`token`/`key` strings appear in `tracing` or `Debug` outputs (verified by redacted `Debug` tests).
- [ ] `cargo clippy -p hesabix-auth --all-targets -- -D warnings` exits 0.
- [ ] `plans/README.md` row `004` updated to `DONE`.

## STOP conditions

- A bcrypt test vector generated from Python `bcrypt` disagrees with Rust `bcrypt` crate on `$2y$` or multibyte truncation.
- `reqwest::dns::Resolve` API version differs materially from plan assumptions (report exact crate version and adjust cleanly).

## Maintenance notes

- Run `password::verify_and_needs_rehash` inside `spawn_blocking` so Argon2id CPU/memory work never starves Tokio worker threads under login bursts.
- Wave 5/6 plugins (webhooks, FX sync, FTP/SFTP, AI providers) MUST construct HTTP clients solely via `hesabix_auth::egress::build_safe_client()`.
