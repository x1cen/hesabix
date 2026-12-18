//! Pure-Rust Dioxus 0.7 Wry/WebView cross-platform client library for Android, Windows, and Linux.
//!
//! Uses system WebView rendering (`dir="rtl"`, CSS logical properties) — never experimental Blitz (`R-20`).

#![forbid(unsafe_code)]

pub mod lock;
pub mod security;
#[cfg(feature = "desktop-ui")]
pub mod ui;
pub mod viewmodels;
