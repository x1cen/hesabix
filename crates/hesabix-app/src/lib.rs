//! Pure-Rust client core & GPUI 0.3 desktop UI shell (`hesabix-app`).
//!
//! Builds headlessly by default (consumed by `hesabix-android-ffi` for the native
//! Kotlin + Jetpack Compose Android app) and enables the native 120 FPS GPU-accelerated
//! GPUI desktop shell for Linux and Windows via `--features desktop-ui`.

#![forbid(unsafe_code)]

pub mod branding;
pub mod lock;
pub mod security;
#[cfg(feature = "desktop-ui")]
pub mod ui;
pub mod viewmodels;
