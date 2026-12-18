# Plan 001: Scaffold Pure-Rust Cargo Workspace, Lints, Policy Files, and Baseline CI

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- Cargo.toml Cargo.lock rust-toolchain.toml .cargo/ deny.toml crates/ .github/workflows/ci.yml`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P1
- **Effort**: S
- **Risk**: LOW
- **Depends on**: none
- **Category**: dx
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

Every downstream crate (`hesabix-core` through `hesabix-app`) relies on a single coherent Cargo workspace with strict compiler/Clippy lints (`unsafe_code = "deny"`, `unwrap_used = "deny"`), pinned Rust Edition 2024 toolchain, dependency-source policy (`deny.toml`), and a green baseline GitHub Actions CI workflow. Establishing this foundation first prevents drift across parallel wave executors and locks in security hygiene (`THREAT-MODEL.md` invariants `G5` and `G8`) before the first line of domain code is written.

## Current state

- Repository `/root/hesabix` currently contains only `LICENSE` (commit `f55ac93`) plus the architecture, threat-model, research, and plan markdown files.
- `rustc` and `cargo` are **not** yet installed on the current host; Step 1 installs the pinned toolchain (or runs on a host where `rustup` is available).
- Settled workspace constraints from `rust/DECISIONS.md` and `rust/RULES.md`:
  - Edition: `2024`, MSRV: `1.88+` (`ADR-012`).
  - Workspace crates: `hesabix-core`, `hesabix-proto`, `hesabix-auth`, `hesabix-db-pg`, `hesabix-server`, `hesabix-local-db`, `hesabix-sync`, `hesabix-app`, `hesabix-migrate`, `hesabix-plugin-sdk` (`ADR-001`).
  - Lints: `unsafe_code = "deny"`, `unwrap_used = "deny"` in lib crates, `#[expect(lint, reason = "...")]` instead of `#[allow]` (`R-06`, `R-07`, `R-08`).
  - CI supply chain: every third-party GitHub Action pinned to a full 40-char commit SHA, default `permissions: contents: read`, zero `pull_request_target` (`ADR-013`, `R-21`).

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Install/check toolchain | `rustc --version && cargo --version` | Rust `>= 1.88.0` |
| Format check | `cargo fmt --all -- --check` | exit 0 |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | exit 0, zero warnings |
| Tests | `cargo test --workspace` | exit 0 |
| Policy check | `cargo deny check` | exit 0 |

## Scope

**In scope** (the only files to create/modify):
- `Cargo.toml`
- `Cargo.lock`
- `rust-toolchain.toml`
- `.cargo/config.toml`
- `.gitignore`
- `deny.toml`
- `crates/hesabix-core/{Cargo.toml,src/lib.rs}`
- `crates/hesabix-proto/{Cargo.toml,src/lib.rs}`
- `crates/hesabix-auth/{Cargo.toml,src/lib.rs}`
- `crates/hesabix-db-pg/{Cargo.toml,src/lib.rs}`
- `crates/hesabix-server/{Cargo.toml,src/main.rs,src/lib.rs}`
- `crates/hesabix-local-db/{Cargo.toml,src/lib.rs}`
- `crates/hesabix-sync/{Cargo.toml,src/lib.rs}`
- `crates/hesabix-app/{Cargo.toml,src/main.rs}`
- `crates/hesabix-migrate/{Cargo.toml,src/main.rs,src/lib.rs}`
- `crates/hesabix-plugin-sdk/{Cargo.toml,src/lib.rs}`
- `.github/workflows/ci.yml`
- `plans/README.md` (status row for 001 only)

**Out of scope** (do NOT touch):
- `LICENSE`, `THREAT-MODEL.md`, `rust/DECISIONS.md`, `rust/MAP.md`
- Domain implementation code inside any crate (leave clean stubs with doc comments + 1 smoke test)
- `.github/workflows/release-prebeta.yml` (owned by Plan 010)

## Git workflow

- Branch: `feat/001-workspace-scaffold`
- Commits: conventional commits (`chore(workspace): scaffold pure-rust cargo workspace and lints`, `ci: add baseline sha-pinned ci workflow`).
- Do NOT push or open a PR unless explicitly instructed.

## Steps

### Step 1: Verify or install Rust toolchain (`1.88+`)

Confirm `rustup`, `rustc`, and `cargo` are installed. If missing on Linux, install via official rustup installer or request operator approval if network policy blocks it; add `clippy` and `rustfmt` components. Pin the concrete installed stable version (e.g., `1.88.0` or newer compatible stable) in `rust-toolchain.toml` with components `["rustfmt", "clippy"]`.

**Verify**: `rustc --version && cargo clippy --version && cargo fmt --version` → prints version `>= 1.88.0` for `rustc` and exits 0.

### Step 2: Create `.gitignore`, `rust-toolchain.toml`, `.cargo/config.toml`, and `deny.toml`

- `.gitignore`: ignore `/target`, `**/*.db`, `**/*.db-wal`, `**/*.db-shm`, `.env`, `*.jks`, `*.keystore`, `*.pfx`, `*.pem`, `dist/`, `bundle/`.
- `.cargo/config.toml`: document clean build defaults without embedding host-specific absolute paths or secrets.
- `deny.toml`: restrict `[sources]` strictly to `unknown-registry = "deny"`, `unknown-git = "deny"`, `allow-registry = ["https://github.com/rust-lang/crates.io-index"]`; configure `[advisories]` to deny unmaintained/unsound/vulnerable crates as configured for pre-beta; configure `[licenses]` allowlist (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Unicode-3.0`, `Zlib`, `MPL-2.0`).

**Verify**: `test -f .gitignore -a -f rust-toolchain.toml -a -f .cargo/config.toml -a -f deny.toml` → exit 0.

### Step 3: Write workspace `Cargo.toml` and all 10 stub crates

Create root `Cargo.toml` with `[workspace]`, `resolver = "3"`, `members = ["crates/*"]`, `[workspace.package]` (`edition = "2024"`, `rust-version = "1.88"`, `license = "MIT"`), shared `[workspace.dependencies]` (pinning `axum = "0.8"`, `tokio = "1"`, `sqlx = "0.8"`, `rusqlite`, `rust_decimal = "1.43"`, `uuid = "1.29"`, `serde = "1"`, `serde_json = "1"`, `thiserror = "2"`, `tracing = "0.1"`, `chrono = "0.4"` — exact resolved versions locked in `Cargo.lock`), and strict `[workspace.lints]`:

```toml
[workspace.lints.rust]
unsafe_code = "deny"
missing_docs = "warn"

[workspace.lints.clippy]
all = { level = "deny", priority = -1 }
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
dbg_macro = "deny"
todo = "deny"
```

Create minimal stub crates inheriting `edition.workspace = true` and `[lints] workspace = true`. Note: keep `crates/hesabix-app` free of heavy WebView/Dioxus build deps until Plan 007 so workspace CI stays fast on day one (or put UI behind a default-off feature until Plan 007).

**Verify**: `cargo metadata --no-deps --format-version 1 | python3 -c "import sys,json; m=json.load(sys.stdin); print(len(m['workspace_members']))"` → prints `10`.

### Step 4: Create baseline `.github/workflows/ci.yml`

Write `.github/workflows/ci.yml` triggered on `push` (`main`) and `pull_request`:
- Top-level `permissions: contents: read`.
- Resolve and pin the **full 40-char commit SHAs** (verified via `gh api` or `git ls-remote`, never guessed!) for `actions/checkout`, `dtolnay/rust-toolchain`, and `Swatinem/rust-cache` (or `taiki-e/install-action`).
- Jobs: `fmt` (`cargo fmt --all -- --check`), `clippy` (`cargo clippy --workspace --all-targets -- -D warnings`), `test` (`cargo test --workspace`), `deny` (`cargo deny check`).
- Do **not** include `pull_request_target` or any signing secrets.

**Verify**: `python3 -c "import yaml; d=yaml.safe_load(open('.github/workflows/ci.yml')); assert d['permissions']=={'contents':'read'}"` → exit 0 (and verify every `uses:` contains `@` followed by 40 hex chars).

### Step 5: Run full local workspace check

**Verify**: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` → all exit 0.

## Test plan

- Add a minimal smoke unit test in `crates/hesabix-core/src/lib.rs` (e.g., `workspace_smoke_check`) confirming `cargo test --workspace` discovers and runs tests across workspace crates.
- If `cargo-deny` is installed locally, run `cargo deny check`; otherwise note it as verified by CI job `deny` and report explicitly.

## Done criteria

- [ ] `cargo metadata --no-deps` lists exactly the 10 workspace crates.
- [ ] `cargo fmt --all -- --check` exits 0.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` exits 0 with zero warnings.
- [ ] `cargo test --workspace` exits 0.
- [ ] Every `uses:` in `.github/workflows/ci.yml` is pinned to a 40-char commit SHA.
- [ ] `LICENSE` is untouched; only in-scope files modified (`git status`).
- [ ] `plans/README.md` row `001` updated to `DONE`.

## STOP conditions

- Host lacks internet access or permission to install Rust toolchain / fetch crates from `crates.io`.
- Any crate version conflict fails to resolve cleanly under Rust Edition 2024 / MSRV 1.88.
- Unable to verify real 40-char commit SHAs for GitHub Actions (never fabricate SHAs!).
- A verification command fails twice after a reasonable fix attempt.

## Maintenance notes

- Do NOT add `dioxus` or `libsqlite3-sys` system-library links into root default builds until Plans 006 and 007 configure platform SDKs cleanly.
- Future plans (`002`–`009`, `012`) inherit `[workspace.lints]` and MUST NOT weaken `unsafe_code` or `unwrap_used` globally.
