//! Cross-platform client entrypoint (`hesabix-app`).
//!
//! Builds headlessly by default and enables the Dioxus 0.7 Wry/System WebView UI shell
//! via `--features desktop-ui` (Linux/Windows) or `--features mobile` (Android APK via `dx`, `R-20`).

#![forbid(unsafe_code)]

#[cfg(not(feature = "ui"))]
use hesabix_app::viewmodels::AppViewState;
#[cfg(not(feature = "ui"))]
use hesabix_proto::i18n::{Locale, MessageKey};

#[cfg(feature = "ui")]
fn main() {
    dioxus::launch(hesabix_app::ui::App);
}

#[cfg(not(feature = "ui"))]
fn main() {
    let state = AppViewState::default();
    println!(
        "{} v{} ({}, dir={}) — {}",
        MessageKey::AppTitle.text(Locale::En),
        env!("CARGO_PKG_VERSION"),
        state.locale.lang_tag(),
        state.locale.dir(),
        state.sync_banner_text()
    );
}
