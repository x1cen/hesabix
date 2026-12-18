# Hesabix v2 Pre-Beta Release Runbook

## Versioning & Tagging
Pre-beta tags follow `v0.1.0-beta.N` (or release candidates `v0.1.0-rc.N`).
Pushing a matching tag triggers [.github/workflows/release-prebeta.yml](../.github/workflows/release-prebeta.yml).

## Required GitHub Repository Configuration
1. **Protected environment**: Create the `release` environment with required reviewers before enabling production signing keys.
2. **Release artifacts produced automatically**:
   - Server binaries (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) + multi-arch GHCR container image (`ghcr.io/<owner>/hesabix-server`).
   - Linux Desktop (`.tar.gz` and `.deb` with `hesabix.desktop` launcher, Dioxus 0.7 Wry/WebKit2GTK).
   - Windows Desktop (`.zip`, MSVC + vendored SQLCipher/OpenSSL).
   - Android native library (`arm64-v8a`, 16 KB ELF LOAD alignment verified, `allowBackup="false"` manifest verified).
   - Supply-chain outputs: CycloneDX SBOM (`sbom-<tag>.cdx.json`), `SHA256SUMS.txt`, and SLSA build provenance attestation.
3. **Full Android `.apk`/`.aab` & Windows Authenticode signing**:
   Configure keystore/certificate secrets inside the `release` environment when promoting beyond pre-beta native library artifacts.

## Security Guarantees
- Every GitHub Action is pinned to an immutable 40-character commit SHA.
- No `pull_request_target` triggers are used.
- Workflow permissions default to `contents: read`; only `publish-release` and `server-docker` escalate narrowly.
- Dynamic metadata is passed via `env:` rather than interpolated inside shell scripts.
- All release builds require `cargo fmt --check`, `clippy -D warnings`, PG16 `NOBYPASSRLS` tests, and `cargo deny check` to pass first.

## Local Verification Before Tagging
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p hesabix-app --features desktop-ui -- -D warnings
cargo run -p hesabix-server -- --dump-openapi | python3 -m json.tool > /dev/null
```
