# Research: GitHub Actions Cross-Platform Builds, Pre-Beta Releases & Supply Chain

## Decision Context

The user requested GitHub Actions for final builds and pre-beta releases across **Server (Linux)**, **Windows**, **Linux Desktop**, and **Android** (`ADR-013`). Following Cloudflare's `SUPPLY-CHAIN-AND-RELEASE.md` methodology, CI configuration is treated as **authorization code**.

## Target Build Matrix (`release-prebeta.yml`)

| Target | Runner | Toolchain / Tooling | Output Artifacts |
|---|---|---|---|
| **Server & Migrator (x86_64)** | `ubuntu-22.04` | Rust pinned stable | `hesabix-server-linux-x86_64.tar.gz`, `hesabix-migrate-linux-x86_64.tar.gz`, GHCR OCI image (`linux/amd64`) |
| **Server & Migrator (arm64)** | `ubuntu-22.04-arm` (or cross) | Rust pinned stable | `hesabix-server-linux-aarch64.tar.gz`, GHCR multi-arch OCI manifest |
| **Linux Desktop** | `ubuntu-22.04` *(glibc compat!)* | `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `dx bundle --release --platform desktop` | `.AppImage`, `.deb`, `.tar.gz` |
| **Windows Desktop** | `windows-latest` | MSVC, Strawberry Perl / NASM (for vendored OpenSSL), `dx bundle --release --platform desktop` (WiX/NSIS) | `.msi`, `-setup.exe` |
| **Android App** | `ubuntu-latest` | JDK 17 (Temurin), Android SDK, **NDK r27+**, `cargo-ndk`, targets `aarch64-linux-android` + `armv7-linux-androideabi`, `dx bundle --release --platform android` | Signed `.apk` (sideload/pre-beta) + `.aab` (Play) |

## Cross-Compilation & Packaging Specifics

1. **Vendored OpenSSL on Windows & Android**:
   - Windows MSVC builds require `perl` (Strawberry Perl) and `nasm` on `PATH` to compile `openssl-src` via `bundled-sqlcipher-vendored-openssl`. Verify in CI before moving to signing.
   - Android builds require `cargo-ndk` (or explicit NDK clang toolchain vars `CC_aarch64_linux_android`, `AR_aarch64_linux_android`, `ANDROID_NDK_HOME`).
   - Run 16KB ELF alignment check (`llvm-readelf -l` verifying `LOAD` segment alignment `0x4000` and `zipalign -c -P 16 4`) on every built `.apk`/`.so`.
2. **Linux Desktop AppImage glibc baseline**:
   - Build strictly on `ubuntu-22.04` (glibc 2.35) so binaries run across Ubuntu 22.04/24.04, Debian 12, Fedora, and Arch. Do NOT build release AppImages on `ubuntu-latest` once it rolls forward past 22.04.
3. **Offline SQLx Verification**:
   - Commit `.sqlx/` query metadata JSON files; run `cargo sqlx prepare --check` in `ci.yml` so compile-time SQL verification works deterministically without requiring live prod DBs.

## Supply-Chain Security Controls (`THREAT-MODEL.md` Surface `S8`)

1. **Full 40-char commit SHA pinning**: Pin every `uses:` action (e.g., `actions/checkout`, `dtolnay/rust-toolchain`, `actions/setup-java`, `android-actions/setup-android`, `taiki-e/install-action`, `actions/attest-build-provenance`, `softprops/action-gh-release`) to an immutable commit SHA with version comment (`# v4.x.y`).
2. **Least-privilege `permissions:`**: Default workflow top-level `permissions: contents: read`. Grant `contents: write`, `packages: write`, `id-token: write`, and `attestations: write` **only** on the single publish job.
3. **Zero `pull_request_target` on untrusted code**: PR checks run strictly under `pull_request` with zero access to signing secrets or write tokens.
4. **Protected `release` Environment**: Store `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`, `WINDOWS_CERT_PFX_BASE64`, `WINDOWS_CERT_PASSWORD`, and optional Linux GPG signing key inside a GitHub Environment named `release` requiring manual approval / tag protection on `v*-beta.*`.
5. **Advisory, License & Source Policy**: Run `cargo-deny check` (`deny.toml` restricting sources strictly to `crates.io` and blocking unapproved copyleft/banned crates) and `cargo-audit` (checking RustSec advisories including `libsqlite3-sys`/`sqlcipher-src` and `openssl-src`) on every PR and weekly schedule.
6. **Integrity & Provenance**: Generate `SHA256SUMS.txt`, a CycloneDX SBOM (`cargo-cyclonedx`), and **GitHub Artifact Attestations** (`actions/attest-build-provenance`) so users verify artifacts independently against GitHub's Sigstore transparency root rather than trusting only a checksum downloaded from the same URL.
7. **Workflow Expression Injection Prevention**: Never interpolate `${{ github.event.* }}`, branch names, or PR titles directly inside `run:` shell commands; pass them through `env:` variables with proper quoting.
8. **Cache Trust Isolation**: Never share Cargo/build caches written by untrusted PR runs with the trusted `release` build job (GitHub scopes PR caches cleanly, and release jobs run from tag refs on `main`).

## Primary Sources

- Dioxus 0.7 bundling & CI: `https://dioxuslabs.com/` (`dx bundle`, `dioxus.toml`).
- Tauri v2 CI comparison: `https://tauri.app/` (`tauri-apps/tauri-action`, `ubuntu-22.04` AppImage note).
- Android 16KB alignment & SQLCipher: `https://www.zetetic.net/`.
- RustSec Advisories: `https://rustsec.org/`.
- Cloudflare `security-audit-skill`: `SUPPLY-CHAIN-AND-RELEASE.md` (SHA pinning, workflow injection, cache mixing, independent attestation root).
- Upstream `hesabix/arc`: `.forgejo/workflows/flutter-windows.yml`.

## Semantic Traps & Pitfalls

1. **Tag-triggered secret leakage**: If anyone with push access can push `v0.1.0-beta.99`, they can trigger release signing. Enforce GitHub **tag protection rulesets** restricting `v*` creation to repository maintainers + required reviewers on the `release` environment.
2. **Release builds accidentally shipping `debug` flags or mock endpoints**: Assert `--release` profile, absence of dev test keys/localhost defaults, and verify compiled feature flags (`no-default-features` / explicit production features) in the publish gate.
3. **`dx` CLI version drift**: Installing unpinned latest `dioxus-cli` can break compatibility with the workspace's pinned `dioxus` crate minor version (`0.7.x`). Always pin the exact `dioxus-cli` version matching `Cargo.lock`.
4. **Unsigned pre-beta expectations**: If code-signing certs are not yet provisioned for Windows/Android on beta 1, publish clearly labeled *unsigned pre-beta* Windows installers / debug-or-prebeta-signed Android APKs in a single explicit flag rather than silently committing a throwaway keystore to git!
