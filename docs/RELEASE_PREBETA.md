# Hesabix v2 Pre-Beta Release Runbook

## Versioning & Tagging
Pre-beta tags follow `v0.1.0-beta.N` (or release candidates `v0.1.0-rc.N`).
Automatic builds on push, pull requests, tags, and schedules are disabled. Trigger [.github/workflows/release-prebeta.yml](../.github/workflows/release-prebeta.yml) manually from the **Actions** tab (or via the GitHub API `workflow_dispatch`) with:
- `version`: artifact version label or pre-beta tag (default `v0.1.0-beta.2`; use a new tag rather than overwriting an already-published release)
- `publish_prerelease`: set `true` to push the GHCR image and publish a GitHub Pre-Release with CycloneDX SBOM, `SHA256SUMS.txt`, and build provenance attestation (default `false`)

## Required GitHub Repository Configuration
1. **Protected environment**: Create the `release` environment with required reviewers before enabling production signing keys.
2. **Release artifacts produced when run**:
   - Server binaries (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) + GHCR container image (`ghcr.io/<owner>/hesabix-server`, `linux/amd64`, pushed when `publish_prerelease=true`).
   - macOS Desktop (`.dmg` and `.tar.gz` for Apple Silicon `arm64` on `macos-15` and Intel `x86_64` on `macos-15-intel`, **GPUI 0.3** Metal/CoreText, macOS Keychain DEK storage, `Hesabix.app` bundle with Retina `AppIcon.icns`, bundled **`GheychiFa`** font, ad-hoc signed for Apple Silicon execution).
   - Linux Desktop (`.tar.gz` and `.deb` with `hesabix.desktop` launcher, hicolor SVG/256px PNG icons, **GPUI 0.3** native GPU UI, bundled **`GheychiFa`** Persian/Latin font).
   - Windows Desktop (`.zip`, **GPUI 0.3** + MSVC + embedded multi-res `hesabix.ico` resource ID 1 + bundled **`GheychiFa`** font + vendored SQLCipher/OpenSSL).
   - Android APKs (`arm64-v8a`, `armeabi-v7a`, `x86_64`, and `universal` splits, **Kotlin + Jetpack Compose Material 3** + Rust JNI `hesabix-android-ffi`, Adaptive + Monochrome Material You icons, bundled **`GheychiFa`** font, 16 KB ELF LOAD alignment verified on 64-bit ABIs, `allowBackup="false"` + `dataExtractionRules` + `apksigner` verified).
   - Supply-chain outputs (when `publish_prerelease=true`): CycloneDX SBOM (`*.cdx.json`), `SHA256SUMS.txt`, and SLSA build provenance attestation.
3. **Android release signing & Windows Authenticode**:
   - The 4 Android PKCS#12 release signing secrets (`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`) are configured as GitHub Repository Actions Secrets, producing an R8-minified, v2/v3-signed release APK verified with `apksigner` and `aapt2 dump xmltree`.
   - The workflow fails closed when `publish_prerelease=true` and any Android signing secret is missing (dry-runs with `publish_prerelease=false` fall back to `assembleDebug`).
   - Configure Windows Authenticode certificate secrets inside the `release` environment when enabling signed Windows desktop binaries.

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
