//! Cross-platform client entrypoint (`hesabix-app`).
//!
//! Builds headlessly by default and enables the native GPUI 0.3 desktop shell
//! for Linux and Windows via `--features desktop-ui`.

#![forbid(unsafe_code)]

#[cfg(not(feature = "desktop-ui"))]
use hesabix_app::viewmodels::AppViewState;
#[cfg(not(feature = "desktop-ui"))]
use hesabix_proto::i18n::{Locale, MessageKey};

#[cfg(feature = "desktop-ui")]
fn main() {
    hesabix_app::ui::run_desktop_app();
}

#[cfg(not(feature = "desktop-ui"))]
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
