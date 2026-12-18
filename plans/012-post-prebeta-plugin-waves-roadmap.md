# Plan 012: Design `hesabix-plugin-sdk` and Wave 3–6 Post-Pre-Beta Plugin Roadmap

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- crates/hesabix-plugin-sdk/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P2
- **Effort**: M
- **Risk**: MED
- **Depends on**: plans/005-axum-v2-core-accounting-api.md, plans/008-core-accounting-ui-screens.md
- **Category**: direction
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

Waves 0–2 deliver a fast, offline-first Core Accounting Pre-Beta covering **49 of 173** upstream `hesabix/arc` routers. This plan defines the stable, type-safe `hesabix-plugin-sdk` boundary (`ADR-014`) and splits the remaining **124 routers** across Waves 3–6 into isolated follow-up plans — keeping the core binary lean while enforcing classification isolation (for Office Automation), Wasmtime sandboxing (for HScript), and SSRF-safe egress across every future plugin.

## Current state

- Pre-beta Core Accounting server (`hesabix-server`) and client (`hesabix-app`) are implemented (Plans `005`, `008`).
- `crates/hesabix-plugin-sdk` is currently a stub crate.
- Remaining 124 upstream routers from `rust/MAP.md`:
  - **Wave 3 (14 routers)**: Tax/Moadian/Zohal (6), FX rates & period-end revaluation (4), BOM/Production Orders/Barcode Labels/Jobs (4).
  - **Wave 4 (13 routers)**: CRM/Enterprise/Club/Warranty/Distribution/Repair (6), Procurement/Fixed Assets/Advanced Production/Payroll (5), Office Automation & Marketplace (2).
  - **Wave 5 (31 routers)**: Messengers/E-commerce (6), Telephony/Notifications (5), Digipay/Wallet/Credit/Pay Pages/Gateways (8), Storage/Backups/FTP (4), Workflows/HScript (3), Announcements/Public Share Pages (5).
  - **Wave 6 (66 routers)**: Support (11), AI/MCP/Voice (17), Admin Operations (38).
- Security constraints from `THREAT-MODEL.md` & `ADR-014`:
  - Static compile-time Cargo feature crates ONLY (no untrusted native `dlopen` plugins).
  - All dynamic user/tenant scripts (HScript replacement) execute inside a **fuel- and memory-capped Wasmtime sandbox** with zero host FS/network access (`S6 I3`).
  - Office Automation classified entities carry `classification_level`, enforced centrally before list projection, search indexing, email/ECE export, webhook dispatch, and AI/MCP summarization (`R-14`, `S6 I4`).
  - Every plugin outbound HTTP client comes solely from `hesabix_auth::egress::build_safe_client()` (`R-12`).

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Test plugin SDK | `cargo test -p hesabix-plugin-sdk` | all pass |
| Clippy | `cargo clippy -p hesabix-plugin-sdk --all-targets -- -D warnings` | exit 0 |

## Scope

**In scope**:
- `crates/hesabix-plugin-sdk/Cargo.toml`
- `crates/hesabix-plugin-sdk/src/{lib,manifest,classification,sandbox,hooks}.rs`
- `crates/hesabix-plugin-sdk/tests/{classification_gate,sandbox_limits}.rs`
- `plans/wave3-6/` (concrete follow-up design briefs/plan stubs for Waves 3, 4, 5, and 6)
- `plans/README.md` (status row for 012 only)

**Out of scope**:
- Implementing the actual Wave 3–6 domain plugins themselves (each plugin crate gets its own numbered implementation plan post-beta after owner prioritization)

## Git workflow

- Branch: `feat/012-plugin-sdk-and-roadmap`
- Conventional commits; do NOT push unless instructed.

## Steps

### Step 1: Implement `hesabix-plugin-sdk` core traits

- `manifest.rs`: `PluginManifest` (`id`, `version`, `required_core_version`, `permissions: Vec<PermissionFlag>`, `menu_items`, `offline_tables`).
- `hooks.rs`: traits `PluginRouter`, `PluginSyncCodec` (registers Tier 1/Tier 2 sync handlers), `PluginMigration` (registers PG v2 + SQLCipher migrations with mandatory RLS assertions), and `PluginMigratorHook` (for `hesabix-migrate`).
- `classification.rs`: `ClassificationLevel` (`Public | Internal | Confidential | Secret`), `RedactionPolicy`, helper `filter_for_reader(level, clearance)` & `allow_external_egress(level)` returning `false` for `Confidential | Secret` (`S6 I4`, `R-14`).

**Verify**: `cargo test -p hesabix-plugin-sdk --test classification_gate` → confirms classified items are denied from AI/MCP, email, webhook, and public export sinks by default.

### Step 2: Implement Wasmtime sandbox boundary stub (`sandbox.rs`)

Feature-gated (`#[cfg(feature = "wasm-sandbox")]`) `HScriptSandbox` executing untrusted WASM bytecode with explicit fuel limit, max linear memory pages, epoch timeout, and zero WASI filesystem/network capabilities (`S6 I3`).

**Verify**: `cargo test -p hesabix-plugin-sdk --features wasm-sandbox --test sandbox_limits` → infinite loop terminates cleanly on fuel exhaustion; over-allocation fails without crashing host process.

### Step 3: Write Wave 3–6 follow-up briefs in `plans/wave3-6/`

Create concise scoping docs (`wave3-tax-fx-bom.md`, `wave4-erp-crm-oa.md`, `wave5-integrations-workflows.md`, `wave6-support-ai-admin.md`) mapping exact upstream routers, tables, plugin feature flags, offline capability tier (`online-only` vs `offline-cached` vs `offline-writable`), and security invariants.

**Verify**: `ls plans/wave3-6/*.md | wc -l` → prints `4`, and `cargo clippy -p hesabix-plugin-sdk --all-targets -- -D warnings` exits 0.

## Test plan

- `classification_gate.rs`: exhaustive matrix across all 4 `ClassificationLevel`s × sinks (`ui_list`, `search_index`, `email`, `ece_export`, `ai_mcp_summary`, `webhook`).
- `sandbox_limits.rs`: infinite-loop WASM module halted by fuel; memory-bomb WASM module halted by max-pages cap.

## Done criteria

- [ ] `hesabix-plugin-sdk` tests pass with and without `wasm-sandbox` feature.
- [ ] All 124 post-beta routers mapped across `plans/wave3-6/*.md`.
- [ ] `cargo clippy -p hesabix-plugin-sdk --all-targets -- -D warnings` exits 0.
- [ ] `plans/README.md` row `012` updated to `DONE`.

## STOP conditions

- `wasmtime` version conflicts with MSRV `1.88` or slows default pre-beta builds when feature is off (keep strictly behind opt-in feature!).

## Maintenance notes

- Prior to starting any Wave 3–6 plugin implementation, verify its tables pass `hesabix-db-pg`'s RLS coverage test and its API routes pass `cross_tenant_http` tests.
