//! Modular static plugin SDK, classification isolation gate, and Wasmtime sandbox contract.

#![forbid(unsafe_code)]

pub mod classification;
pub mod hooks;
pub mod hscript;
pub mod manifest;
pub mod registry;
pub mod sandbox;

pub use classification::{ClassificationLevel, DataSink, allow_sink};
pub use hooks::{HesabixPlugin, PluginError, PluginSyncCodec};
pub use hscript::{HScriptAggOp, HScriptOutput, HScriptQuery, evaluate_hscript_sandboxed};
pub use manifest::{OfflineCapability, PluginManifest};
pub use registry::{
    PluginEvent, PluginHook, PluginHookResult, PluginRegistry, builtin_wave_manifests,
};
pub use sandbox::{SandboxError, SandboxLimits};
