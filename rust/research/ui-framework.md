# Research: Cross-Platform 100% Pure Rust UI Framework (Android, Windows, Linux)

## Decision Context

Hesabix v2 requires a brand-new 100% pure-Rust UI built from scratch targeting **Android**, **Windows**, and **Linux** (`ADR-001`, `ADR-002`) with:
- Complete **Persian (Farsi) RTL** layout mirroring, Arabic/Persian glyph shaping, and mixed BiDi text (Persian labels with English SKUs, IBANs/Sheba numbers, and numeric codes).
- Direct, low-latency access to an in-process encrypted SQLCipher local database (`hesabix-local-db`) and sync engine (`hesabix-sync`).
- Automated GitHub Actions cross-platform bundling (`.apk`/`.aab`, `.msi`/`.exe`, `.AppImage`/`.deb`).

## Options Evaluated

| Option | Rendering Stack | Pure Rust? | Persian RTL / BiDi | Local DB Integration | CI Packaging |
|---|---|---|---|---|---|
| **Dioxus 0.7 (Wry/WebView)** *(recommended)* | Windows WebView2, Linux WebKitGTK 4.1, Android System WebView (Chromium) | Yes (`rsx!` macro in Rust) | Production-ready HTML/CSS (`dir="rtl"`, CSS logical properties, full HarfBuzz/Chromium/WebKit shaping) | Direct in-process Rust calls (zero JSON IPC bridge) | Unified `dx bundle` across desktop and mobile |
| **Tauri v2 + Leptos/Dioxus WASM** | Same system WebViews (Wry/Tao) | Split Rust backend + WASM frontend | Production-ready HTML/CSS | Serialized IPC bridge (`tauri::command`) required between UI and `hesabix-local-db` | `tauri-action` + `tauri android build` (maturest bundler) |
| **Slint** | Native Wayland/X11, Win32, Android backend; Parley/Fontique text layout | Rust + `.slint` DSL | Text shaping present; **automatic layout mirroring is incomplete**, requiring manual `is-rtl` bindings and custom Android IME RTL verification | Direct in-process Rust calls | Requires custom Gradle/installer scripts |
| **Dioxus 0.7 Native (Blitz/WGPU)** | Experimental WGPU HTML/CSS renderer | Yes | **Not ready** for complex Arabic/Persian shaping and BiDi input fields | Direct in-process Rust calls | Same `dx` CLI |
| **Flutter + Rust FFI** *(rejected per user choice A1)* | Impeller/Skia | No (Dart UI) | Mature | Requires `flutter_rust_bridge` FFI | Multi-toolchain CI |

## Recommendation

Adopt **Dioxus 0.7** with the **default Wry/System WebView renderer** (never Blitz for pre-beta). This gives:
- One language (Rust) across UI, domain math, validation, SQLCipher storage, and sync.
- Evergreen Chromium/WebKit RTL shaping, accessibility, selection/copy-paste, printing (`window.print()` / PDF export), and mobile soft-keyboard IME support for Persian.
- `Subsecond` hot-patching during development on desktop/mobile.

**Fallback trigger**: If `dx bundle --platform android` exhibits blocking build or packaging regressions alongside `rusqlite` `bundled-sqlcipher-vendored-openssl` during Plan 007/010, switch cleanly to **Tauri v2 + Dioxus-Web/Leptos WASM** without rewriting `hesabix-core`, `hesabix-local-db`, or `hesabix-sync`.

## Primary Sources

- Dioxus 0.7 release & platform docs: `https://dioxuslabs.com/`, `https://crates.io/crates/dioxus` (Wry/Tao WebView architecture, `dioxus.toml` mobile config, `dx bundle --platform android`, experimental WGPU/Blitz caveat).
- Tauri v2 docs: `https://tauri.app/` (WebView2 on Windows, `webkit2gtk-4.1` on Linux, Android System WebView, `tauri-apps/tauri-action`).
- Slint text & RTL status: `https://slint.dev/` (Fontique/Parley transition, Gettext `@tr`, manual `is-rtl` layout guidance, Android virtual keyboard progress).
- Upstream UI baseline: `hesabix/arc` — `hesabixUI/hesabix_ui/pubspec.yaml` (Flutter 3.47.2, `YekanBakhFaNum` + `Vazirmatn` + `Roboto` font assets, `dio`, `connectivity_plus`, no SQLite), `build_linux.sh`, `.forgejo/workflows/flutter-windows.yml`.

## Semantic Traps & Pitfalls

1. **Do NOT enable Dioxus Native / Blitz renderer for RTL**: Complex Arabic/Persian shaping (contextual ligatures, ZWJ/ZWNJ half-spaces `نیم‌فاصله`) and BiDi cursor movement in `<input>` fields are immature compared to WebView2/WebKitGTK/Android WebView.
2. **Linux `glibc` compatibility for AppImage**: Build Linux desktop binaries on **`ubuntu-22.04`**, not `ubuntu-latest` (24.04+), to prevent `GLIBC_2.38 not found` crashes on older enterprise Ubuntu/Debian workstations.
3. **Linux WebKitGTK 4.1 system dependency**: Package `.deb` with `libwebkit2gtk-4.1-0` and `libgtk-3-0` declared explicitly; document WebView2 Evergreen bootstrapper fallback for Windows Server / older Windows 10 machines.
4. **BiDi numeral and punctuation corruption**: Wrap SKU codes, invoice numbers (`OFF-A1B2-0001`), IBAN/Sheba strings, phone numbers, and negative currency values in `<bdi dir="ltr">...</bdi>` inside RTL pages; otherwise Chromium/WebKit reverses minus signs and separators.
5. **ZWNJ (half-space, `U+200C`) preservation**: Persian accounting labels (`کسب‌وکار`, `بدهکار`, `دریافتنی‌ها`, `حساب‌ها`) rely on `U+200C`; never run naive whitespace-collapsing regexes that strip ZWNJ during UI rendering or FTS indexing.
6. **WebView origin security**: Dioxus Wry hosts local bundled content; do **not** render untrusted HTML/Markdown (e.g., customer notes, invoices, future email threads) with `dangerous_inner_html` without strict sanitization, and block navigation to arbitrary external origins inside the app WebView (`THREAT-MODEL.md` surface `S5`).
