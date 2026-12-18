//! Modular static plugin SDK, classification isolation gate, and Wasmtime sandbox contract.

#![forbid(unsafe_code)]

pub mod classification;
pub mod hooks;
pub mod manifest;
pub mod sandbox;

pub use classification::{ClassificationLevel, DataSink, allow_sink};
pub use hooks::{HesabixPlugin, PluginError, PluginSyncCodec};
pub use manifest::{OfflineCapability, PluginManifest};
pub use sandbox::{SandboxError, SandboxLimits};
