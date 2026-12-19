# Hesabix v2 — Pure Rust Backend, GPUI Desktop & Kotlin Compose Android

Hesabix v2 is a greenfield, **offline-first accounting platform** rewritten from scratch (inspired by [`hesabix/arc`](https://source.hesabix.ir/hesabix/arc)), targeting **Linux Server**, **Android**, **macOS**, **Windows**, and **Linux Desktop**.

> **Status**: **Complete Wave 1–6 parity (`173 / 173` upstream routers • `273` route paths / `386` HTTP method handlers)** implemented in pure Rust and tested against PostgreSQL 16 (`0001..0015`, `FORCE RLS` + `NOBYPASSRLS`) and bundled AES-256 **SQLCipher** (`0001..0003`, zero `REAL`). Includes all 49 Wave 1 routers (plus 18 extended routers), `ADR-014` plugin runtime (`16` compiled manifests + lifecycle hooks + sandboxed HScript evaluator), Wave 3 (`14/14`: Tax/Moadian, Zohal, FX revaluation, BOM/production, Code39 SVG barcodes, jobs), Wave 4 (`13/13`: CRM, club, warranty, distribution, repair, procurement, fixed assets, Iranian payroll, classified OA, marketplace), Wave 5 (`31/31`: integrations, telephony/notifications SSE, 5 Iranian payment gateways **Zarinpal/Zibal/IDPay/DigiPay/IranDargah**, wallet/pay pages, gzip+SHA-256 backups, storage, workflows, share links), Wave 6 (`66/66`: support, local AI/voice & tenant-pinned MCP, superadmin console with live RAM/swap telemetry), standalone `hesabix-migrate` CLI (`Plan 009`), pure-Rust **Persian/RTL PDF (`GheychiFa`) / OOXML `.xlsx` / UTF-8 BOM CSV** exports, **GPUI 0.3** desktop, **Kotlin + Jetpack Compose** Android JNI, and self-hosted Web Portal. GitHub Actions workflows run **manually only** (`workflow_dispatch`).

## Key Architecture Highlights

- **Pure-Rust Server Stack**: Axum 0.8 + `sqlx-core`/`sqlx-postgres` 0.8.6 (PostgreSQL 16 with `FORCE ROW LEVEL SECURITY` and `NOBYPASSRLS`, zero `sqlx-sqlite`/`sqlx-mysql`/`rsa`), pure **Argon2id** + Ed25519 JWT auth, DNS-pinning SSRF egress guard, stripped ThinLTO release binary (~7.5 MB).
- **Native GPUI 0.3 Desktop (`https://gpui.rs/`)**: macOS (Apple Silicon `arm64` & Intel `x86_64`, Metal + CoreText + macOS Keychain, `.dmg` & `.tar.gz` with Retina `AppIcon.icns`), Linux (Wayland/X11 + Vulkan), and Windows (Direct3D 11 + DirectWrite) desktop apps built with `gpui-kit 1.0` (`--features desktop-ui`, zero WebView / WebKit2GTK), supporting up to **120 FPS** GPU rendering, bundled **`GheychiFa`** Persian/Latin UI font (Vazirmatn + Plus Jakarta Sans, SIL OFL 1.1), cross-platform app icons (macOS `.icns`, Linux hicolor SVG/PNG, Windows embedded multi-res `.ico`), Persian RTL (`dir="rtl"`), English LTR, Jalali calendar, and `MC = OFF` single-currency mode.
- **Native Android App (`apps/android/`)**: Completely rewritten **Neo-Fintech Kotlin + Jetpack Compose Material 3** UI backed by a dedicated panic-safe Rust JNI bridge (`crates/hesabix-android-ffi/` + `nativeInvoke`) and full offline SQLCipher core accounting (`0002_full_core_accounting.sql`): Hero liquidity card & 7-day cashflow chart, multi-line POS cart (all 7 invoice kinds, VAT %, discounts, FTS5 search, shareable receipts), Treasury (Banks, Cash, Petty Cash, Transfers, Expenses/Income), Sayad Checks with due alerts & lifecycle transitions, **Offline Iranian Bank SMS Parser**, Warehouses & stock documents, Contacts with balances/dial/SMS reminders, Jalali Date Picker sheet, Financial Reports (P&L, Trial Balance, Balance Sheet, AR/AP, formula-safe CSV), persisted **Argon2id PIN + `BiometricPrompt`**, multi-ABI APK splits (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `universal`), Adaptive + Monochrome Material You app icons, bundled **`GheychiFa`** typography, `ConnectivityManager.NetworkCallback` reconnect awareness, and hardened manifest (`allowBackup="false"`, `fullBackupContent="false"`, `dataExtractionRules`, `usesCleartextTraffic="false"`, uncompressed 16 KB page-aligned 64-bit native libraries).
- **Accounting-Safe Offline Mode**: Per-`(user, business)` AES-256 encrypted **SQLCipher** local SQLite database (`PRAGMA key` statement #1, SQLite 3.54.1, OS keystore abstraction with Argon2id passphrase fallback on headless Linux), ZWNJ-folded FTS5 Persian search, exact `rust_decimal::Decimal` math (zero `f32`/`f64`, zero SQLite `REAL`), transactional outbox with idempotency keys, Tier 1 master merge, Tier 2 append-only financial documents with immutable provisional offline codes (`OFF-<device_short>-<seq>`) remapped to canonical sequential server codes on sync, and Conflict Review Queue.
- **Manual, Hardened CI & Pre-Beta Releases**: SHA-pinned GitHub Actions workflows with `lld`, parallel ThinLTO (`codegen-units = 16`), layered caching (Cargo, BuildKit/GHA Docker, Strawberry Perl/NASM, Android NDK/SDK, Gradle), `cargo-audit`/`cargo-deny`, CycloneDX SBOM, provenance attestations, and Android 16 KB ELF alignment verification — all triggered manually via `workflow_dispatch`.

## Comparison: Original (`hesabix/arc`) vs. Hesabix v2

*(Persian version: [docs/ARCHITECTURE_COMPARISON.md](docs/ARCHITECTURE_COMPARISON.md))*

| Dimension | Original (`hesabix/arc`) | Rewritten (Hesabix v2) |
| :--- | :--- | :--- |
| **Backend (Server)** | Python / FastAPI (interpreted, GIL-limited) | **Rust 1.100 / Axum 0.8** (compiled with ThinLTO, no GIL, ~7.5 MB binary) |
| **Server Database** | PostgreSQL / SQLAlchemy (app-level tenant isolation) | **PostgreSQL 16 + `sqlx-core`/`sqlx-postgres`** with `FORCE ROW LEVEL SECURITY` and `NOBYPASSRLS` |
| **Android UI** | Dart / Flutter (separate Impeller/Skia engine) | **Kotlin + Jetpack Compose Material 3** native UI + panic-safe Rust JNI bridge (`hesabix-android-ffi`) |
| **Desktop UI (macOS, Windows & Linux)** | Dart / Flutter | **GPUI 0.3 (`gpui-kit 1.0`, `https://gpui.rs/`)** native GPU rendering up to **120 FPS** (Metal / D3D11 / Wayland / X11, zero WebView) |
| **Linux Desktop Support** | Disabled or limited | **Full native support** (`.deb` & `.tar.gz`, zero WebKit2GTK dependency) |
| **Offline Mode** | Online-dependent / no transactional sync queue | **Full offline mode** on Android, macOS, Windows & Linux via **SQLCipher AES-256** (SQLite 3.54.1) and ZWNJ-folded FTS5 search |
| **Sync Protocol** | No accounting-safe auto-sync protocol | **Hybrid Sync (Push-first-then-Pull)**: UUIDv7, HLC clocks, idempotent outbox, immutable `OFF-<device>-<seq>` provisional codes, Conflict Review Queue |
| **Financial Math** | Float risk in client layers | **100% exact `rust_decimal`** (zero `f32`/`f64` or SQLite `REAL` anywhere) |
| **Crypto & Security** | Legacy algorithm support (`bcrypt`, etc.) | **Pure Argon2id** + **Ed25519** (zero `bcrypt`), encrypted local vault, Argon2id PIN lock, Android backup/extraction disabled |
| **Memory Safety & Quality** | Runtime exceptions / null / type errors | `#![forbid(unsafe_code)]` across core crates (thin `catch_unwind` JNI layer only), clippy denies `unwrap`/`expect`/`panic` |
| **Supply Chain & CI/CD** | No strict advisory gate or SBOM | **GitHub Actions** (manual `workflow_dispatch`), 40-char SHA pinning, `cargo-deny`, `cargo-audit` (0 vulnerabilities), CycloneDX SBOM, Build Provenance, Android 16 KB page-alignment gate |
| **Build Speed** | Full dependency rebuilds | `lld` linker, parallel ThinLTO (`codegen-units = 16`), BuildKit/GHA Docker cache, `Swatinem/rust-cache`, cached Perl/NASM & NDK/Gradle |
| **Legacy Migration** | Coupled to legacy schema | **Independent Greenfield** (`ADR-015`): clean-slate architecture with zero legacy migration baggage |

## Workspace Layout

```text
crates/
├── hesabix-core/         # Pure domain: UUIDv7 IDs, HLC, Decimal math, Jalali, double-entry ledger, FIFO/LIFO/WA
├── hesabix-proto/        # Greenfield /api/v2/* & sync DTOs, ApiError, bilingual MessageKey, OpenAPI schemas
├── hesabix-auth/         # Pure Argon2id, Ed25519 JWT/refresh rotation, MCP keys, TenantContext, DNS-pinned egress
├── hesabix-db-pg/        # sqlx-core + sqlx-postgres v2 schema, FORCE RLS, deferred balance trigger, changelog
├── hesabix-server/       # Axum 0.8 REST API & sync server, firewall/rate-limit, SSE wake hints, /api/v2/plugins
├── hesabix-local-db/     # Bundled SQLCipher SQLite, WAL, DEK provider, FTS5 Persian search, secure wipe
├── hesabix-sync/         # Push-first-then-pull engine, backoff, provisional remap, conflict queue, worker
├── hesabix-app/          # Cross-platform client viewmodels, security helpers, Argon2id PIN lock & GPUI 0.3 UI
├── hesabix-android-ffi/  # Panic-safe JNI cdylib bridge exposing SQLCipher + sync core to Kotlin Compose Android
├── hesabix-plugin-sdk/   # ADR-014 plugin traits, lifecycle registry, classification gate, sandboxed HScript
└── hesabix-migrate/      # Plan 009 legacy PG read-only migration CLI, fail-closed perms, UUIDv7 map, parity gate

apps/
└── android/              # Native Kotlin + Jetpack Compose Material 3 Android application (Gradle 8.11 / AGP 8.7)
```

## Build & Verify

```bash
# Lint & format
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p hesabix-app --features desktop-ui -- -D warnings

# Run tests (set TEST_OWNER_DATABASE_URL for live PostgreSQL 16 RLS/sync tests)
PROPTEST_CASES=2000 cargo test --workspace
cargo test -p hesabix-android-ffi
cargo test -p hesabix-app --features desktop-ui

# Run GPUI 0.3 native desktop app (Linux requires Wayland/X11/Vulkan/Fontconfig dev libs)
cargo run -p hesabix-app --features desktop-ui

# Build multi-ABI Android Rust JNI libraries & Kotlin Jetpack Compose APKs
CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384" \
CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384" \
  cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -o apps/android/app/src/main/jniLibs build --release --locked -p hesabix-android-ffi
(cd apps/android && gradle assembleDebug --no-daemon --parallel --build-cache)

# Export OpenAPI 3.1 JSON
cargo run -p hesabix-server -- --dump-openapi
```

## Docker Compose Quick Start

Runs PostgreSQL 16 with **dual-role `FORCE RLS` isolation** (`hesabix_owner` in the one-shot `migrate` container via `--migrate-only`, and `NOBYPASSRLS` `hesabix_app` in the hardened read-only `server` container):

```bash
cp .env.example .env
# Edit .env and set strong POSTGRES_* passwords and ED25519_PRIVATE_KEY_PEM
docker compose up -d --build
curl http://127.0.0.1:8080/api/v2/health
```

Files: [docker-compose.yml](docker-compose.yml) · [.env.example](.env.example) · [deploy/postgres/01-init-roles.sh](deploy/postgres/01-init-roles.sh).

## White-Label Branding (Name & Logo) & Custom Server URL

- **Web Portal & Server API**: Open `http://127.0.0.1:8080/` (or your HTTPS domain) for the self-hosted, zero-CDN web portal with live **Brand Name + PNG/JPEG/WebP Logo** settings (`<= 256 KiB`; SVG rejected). Configure defaults via `BRAND_NAME`, `BRAND_LOGO_PATH`, or `BRAND_LOGO_BASE64` / `BRAND_LOGO_MIME`, or update at runtime via `PUT /api/v2/branding` (instance-wide) and `PUT /api/v2/businesses/branding` (per-business RLS override). Public read endpoints: `GET /api/v2/branding` and `GET /api/v2/branding/logo`. Exported PDF/XLSX/CSV report titles automatically use the effective brand name.
- **Android & GPUI Desktop Apps**: Both clients let you enter and persist a **Custom Server URL** (any `https://` endpoint including custom ports/subpaths, plus `http://` strictly for loopback/RFC1918 LAN servers; Bearer tokens remain strictly in RAM), automatically fetch the server's brand name and logo, or customize branding locally.
- **Server-Side Client Sync Tracking (`last_sync_at`)**: PostgreSQL tracks each device's authoritative UTC `last_sync_at`, `last_push_at`, `last_pull_at`, `last_server_seq`, and `lag_events` in RLS-protected `sync_clients` (`0008_sync_clients.sql`). Exposed via `GET /api/v2/sync/clients`, `GET /api/v2/sync/clients/me`, and `GET /api/v2/sync/clients/{device_id}` as well as `last_sync_at` on push/pull responses, the Web Portal, and Android Sync tab.
- **Persistent Sessions (Zero Repeated Logins)**: The Web Portal uses rotating 30-day **`HttpOnly; SameSite=Strict`** refresh cookies (`/api/v2/auth/refresh`, zero `localStorage`), while Android and GPUI Desktop store session tokens strictly **inside the AES-256 encrypted SQLCipher vault** with automatic refresh rotation on expiry until explicit sign out.

## Manual CI & Release Builds

Automatic builds on push, pull requests, tags, and schedules are **disabled** to avoid unwanted CI runs. Run any workflow manually from the repository **Actions** tab (or via the GitHub API `workflow_dispatch`):

| Workflow | File | Purpose |
| :--- | :--- | :--- |
| **CI** | [.github/workflows/ci.yml](.github/workflows/ci.yml) | Format, Clippy (incl. GPUI desktop), live PostgreSQL 16 tests, and `cargo-deny` |
| **Security Audit** | [.github/workflows/security-audit.yml](.github/workflows/security-audit.yml) | `cargo-audit` and `cargo-deny` advisory & policy check |
| **Pre-Beta Release** | [.github/workflows/release-prebeta.yml](.github/workflows/release-prebeta.yml) | Builds Linux/ARM64 server, GHCR image, GPUI macOS (`arm64` & `x86_64` `.dmg`/`.tar.gz`), Linux (`.AppImage`/`.deb`/`.tar.gz`), Windows (`.msi`/`.zip`), and multi-ABI Kotlin Jetpack Compose Android APKs (optional `publish_prerelease` input publishes GHCR image + GitHub Pre-Release with CycloneDX SBOM & build provenance) |

## Documentation Index

| Area | Document |
|---|---|
| Architecture Comparison (FA) | [docs/ARCHITECTURE_COMPARISON.md](docs/ARCHITECTURE_COMPARISON.md) |
| Rewrite Map (173/173 routers) | [rust/MAP.md](rust/MAP.md) · [docs/PARITY_AUDIT.md](docs/PARITY_AUDIT.md) |
| Android Neo-Fintech UI Spec | [docs/ANDROID_UI_SKILL_SPEC.md](docs/ANDROID_UI_SKILL_SPEC.md) |
| ADRs (`ADR-001`–`ADR-015`) | [rust/DECISIONS.md](rust/DECISIONS.md) |
| Rules (`R-01`–`R-21`) & Glossary | [rust/RULES.md](rust/RULES.md) · [rust/GLOSSARY.md](rust/GLOSSARY.md) |
| Threat Model & Pre-Beta Audit | [THREAT-MODEL.md](THREAT-MODEL.md) · [docs/SECURITY_AUDIT_PREBETA.md](docs/SECURITY_AUDIT_PREBETA.md) |
| Pre-Beta Release Runbook | [docs/RELEASE_PREBETA.md](docs/RELEASE_PREBETA.md) |
| Plans (`001`–`012`) & Wave 3–6 | [plans/README.md](plans/README.md) · [rust/HANDOFF.md](rust/HANDOFF.md) |

## License

See [LICENSE](LICENSE).
