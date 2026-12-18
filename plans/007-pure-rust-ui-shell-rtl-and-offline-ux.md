# Plan 007: Build Pure-Rust Dioxus 0.7 UI Shell, Persian RTL, Jalali Picker & Offline UX (`hesabix-app`)

> **Executor instructions**: Follow this plan step by step. Run every verification command and confirm the expected result before moving to the next step. If anything in the "STOP conditions" section occurs, stop and report — do not improvise. When done, update the status row for this plan in `plans/README.md` — unless a reviewer dispatched you and told you they maintain the index.
>
> **Drift check (run first)**: `git diff --stat f55ac93..HEAD -- crates/hesabix-app/`
> If any in-scope file changed since this plan was written, compare the "Current state" excerpts against the live code before proceeding; on a mismatch, treat it as a STOP condition.

## Status

- **Priority**: P1
- **Effort**: M
- **Risk**: HIGH
- **Depends on**: plans/006-encrypted-local-sqlite-and-sync-engine.md
- **Category**: migration
- **Planned at**: commit `f55ac93`, 2026-12-18

## Why this matters

This plan establishes the 100% pure-Rust cross-platform UI shell for **Android, Windows, and Linux** using **Dioxus 0.7 (Wry/System WebView renderer)** (`ADR-002`, `R-20`). Building the RTL-first design system, Jalali date picker, live offline/sync status bar, Conflict Review Drawer, local lock screen, and hardened platform manifests before writing individual accounting screens guarantees consistent UX and security (`THREAT-MODEL.md` surface `S5`) across all screens in Plan 008.

## Current state

- `hesabix-core`, `hesabix-proto`, `hesabix-local-db`, and `hesabix-sync` are complete (Plans `002`, `006`).
- `crates/hesabix-app` is currently a stub crate.
- Hard architectural constraints from `ADR-002` & `rust/research/ui-framework.md`:
  - **Use Dioxus 0.7 with default Wry/WebView renderer ONLY** — do **NOT** enable experimental WGPU/Blitz renderer (`R-20`).
  - **Persian RTL first**: `<html dir="rtl" lang="fa">` for `fa`, `<html dir="ltr" lang="en">` for `en`; CSS logical properties (`margin-inline-start`, `padding-inline-end`, `text-align: start`); `<bdi dir="ltr">` wrapper component for SKU codes, invoice numbers (`OFF-A1B2-000001`), Sheba/card numbers, and signed numeric amounts.
  - Bundle `Vazirmatn` (Regular/Bold) and `YekanBakhFaNum` TTF fonts (matching upstream `hesabixUI/hesabix_ui/pubspec.yaml` font family choices; confirm license/asset import cleanly from approved font sources).
  - Hardened WebView: packaged local origin only, no `dangerous_inner_html` on untrusted text, external links open in OS browser only for validated `https://` URLs.
  - Android manifest: `android:allowBackup="false"`, `data_extraction_rules.xml` excluding vault paths, `android:exported="false"` on internal components.

## Commands you will need

| Purpose | Command | Expected on success |
|---|---|---|
| Check desktop app | `cargo check -p hesabix-app` | exit 0 |
| Test components/logic | `cargo test -p hesabix-app` | all pass |
| Clippy | `cargo clippy -p hesabix-app --all-targets -- -D warnings` | exit 0 |
| Bundle Linux desktop | `dx bundle --release --platform desktop` | produces bundle on Linux with `libwebkit2gtk-4.1-dev` |
| Raw HTML check | `grep -rn "dangerous_inner_html" crates/hesabix-app/src` | no matches |

## Scope

**In scope**:
- `crates/hesabix-app/Cargo.toml`
- `crates/hesabix-app/Dioxus.toml`
- `crates/hesabix-app/assets/{styles/tokens.css,styles/app.css,fonts/}` (licensed `Vazirmatn` / `YekanBakhFaNum` / `Roboto` TTFs)
- `crates/hesabix-app/android/` (hardened `AndroidManifest.xml`, `data_extraction_rules.xml`, Kotlin Keystore bridge if needed by `DbKeyProvider`)
- `crates/hesabix-app/src/{main,app_state,routes,theme,platform/mod,platform/webview,platform/connectivity,platform/keystore_android,lock}.rs`
- `crates/hesabix-app/src/components/{mod,bidi_text,money_input,jalali_date_picker,data_table,sync_banner,conflict_drawer,toast,modal,empty_state,nav_shell}.rs`
- `crates/hesabix-app/tests/ui_helpers.rs`
- `plans/README.md` (status row for 007 only)

**Out of scope**:
- Full domain accounting screens (Plan 008)
- CI release signing/packaging workflows (Plan 010)

## Git workflow

- Branch: `feat/007-dioxus-rtl-shell`
- Conventional commits; do NOT push unless instructed.

## Steps

### Step 1: Configure Dioxus 0.7 workspace crate and assets

- Pin `dioxus = "0.7"` (Wry/desktop + mobile features; **no** `native`/Blitz feature!).
- Configure `Dioxus.toml` with app identifier (`ir.hesabix.app`), desktop window defaults, Linux desktop entry, Windows metadata, Android package/minSdk/permissions (`INTERNET`, `ACCESS_NETWORK_STATE`, `USE_BIOMETRIC`, zero unnecessary storage/location permissions!).
- Add `tokens.css` & `app.css` using CSS logical properties, dark/light theme CSS variables, high-contrast accounting table styles, responsive breakpoints (`< 768px` mobile bottom-nav layout for Android, `>= 768px` collapsible sidebar for Windows/Linux).

**Verify**: `cargo check -p hesabix-app && ! grep -rn "blitz" crates/hesabix-app/Cargo.toml` → exits 0.

### Step 2: Build platform bridges (`webview.rs`, `connectivity.rs`, `keystore_android.rs`, `lock.rs`)

- `webview.rs`: validate external URLs strictly against `https://` allowlist before opening via OS browser launcher; disable navigation to non-packaged origins inside the app WebView (`S5 I1`).
- `connectivity.rs`: OS network-state hook feeding `hesabix-sync`'s connectivity event channel (Linux NetworkManager/polling fallback, Windows network connectivity API, Android `ConnectivityManager` callback).
- `keystore_android.rs`: JNI bridge (isolated in one minimal module with `// SAFETY:` comments per `R-07`) wrapping Android Keystore AES-256-GCM key storage for `hesabix-local-db`'s `DbKeyProvider`.
- `lock.rs`: optional local PIN (Argon2id-hashed) + OS biometric unlock screen triggered on cold start (optional) or inactivity timeout.

**Verify**: `cargo clippy -p hesabix-app --all-targets -- -D warnings` → exits 0.

### Step 3: Build core reusable RTL/accounting UI components

- `bidi_text.rs`: `<Bdi>` wrapper for codes, invoice numbers, Sheba, phones, negative amounts.
- `money_input.rs`: parses Persian (`۰-۹`), Arabic (`٠-٩`), and ASCII digits into `hesabix_core::money::Money` with thousand separators and currency-aware `decimal_places` — never uses `f64`!
- `jalali_date_picker.rs`: interactive Jalali/Gregorian switcher calendar backed directly by `hesabix_core::calendar` (handles leap years and `Esfand 30`).
- `nav_shell.rs`: responsive sidebar (Windows/Linux) + bottom nav/drawer (Android), language toggle (`fa` RTL / `en` LTR), business switcher trigger, and `MC = OFF` flag propagation.
- `sync_banner.rs`: live indicator driven by `hesabix-sync` `SyncStatus` watch channel (`آنلاین / همگام` • `آفلاین — N تغییر در صف` • `در حال همگام‌سازی...` • `M تعارض نیازمند بررسی` • manual "Sync Now" button).
- `conflict_drawer.rs`: displays quarantined `sync_conflicts` side-by-side (local vs server values, `ConflictReason` in Persian/English) with explicit buttons for `accept_server`, `rebase_and_resubmit`, `save_as_new_draft`, and `export_payload`.
- `data_table.rs`: virtualized/paginated RTL-aware accounting table with sticky headers, sorting, and CSV/export filename sanitization (`S5 I4` formula-injection escaping).

**Verify**: `cargo test -p hesabix-app && ! grep -rn "dangerous_inner_html" crates/hesabix-app/src` → exits 0.

### Step 4: Harden Android manifest and smoke-run desktop shell

Verify `crates/hesabix-app/android/AndroidManifest.xml` specifies `android:allowBackup="false"`, `android:fullBackupContent="false"`, `android:dataExtractionRules="@xml/data_extraction_rules"`, and `android:exported="false"` on non-launcher components. Launch desktop shell against an in-process temporary encrypted SQLCipher DB in dev mode (smoke-testing Persian RTL layout, theme toggle, Jalali picker, and sync banner transitions).

**Verify**: `cargo check -p hesabix-app && test -f crates/hesabix-app/android/AndroidManifest.xml` → exits 0 (Linux GUI/Android emulator screenshot check performed manually or in CI).

## Test plan

- `ui_helpers.rs`: `money_input` parsing (`"۱۲۵٬۰۰۰٫۵۰"`, `"-5000"`, `IRR` 0-decimal vs `USD` 2-decimal, invalid strings rejected); `bidi_text` formatting; CSV formula-injection escaping (`=cmd`, `+1`, `-1`, `@SUM`); external URL allowlist rejecting `javascript:`, `file:`, `http://127.0.0.1`.
- Android manifest XML assertion test confirming `allowBackup="false"`.

## Done criteria

- [ ] `cargo check -p hesabix-app` and `cargo test -p hesabix-app` exit 0.
- [ ] Zero `dangerous_inner_html` and zero `blitz` dependencies in `crates/hesabix-app`.
- [ ] Hardened `AndroidManifest.xml` and `data_extraction_rules.xml` present.
- [ ] `cargo clippy -p hesabix-app --all-targets -- -D warnings` exits 0.
- [ ] `plans/README.md` row `007` updated to `DONE`.

## STOP conditions

- `dx` CLI `0.7.x` or `libwebkit2gtk-4.1-dev` fails to build cleanly with `rusqlite` SQLCipher on Android or desktop -> pause and evaluate the `ADR-002` swap trigger (Tauri v2 + Leptos/Dioxus-Web WASM).
- Font licensing prevents bundling `YekanBakhFaNum` directly in the repository (bundle open-licensed `Vazirmatn` OFL + `Roboto` Apache-2.0 first and ask owner before adding proprietary fonts!).

## Maintenance notes

- Keep all user-visible strings inside `hesabix-proto::i18n::MessageKey` (zero hardcoded Persian/English literals scattered inside RSX screens).
- Check `merged AndroidManifest.xml` in Plan 010/011 because Gradle plugins can silently inject `exported="true"` or extra permissions.
