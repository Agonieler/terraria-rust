//! Native cross-platform modding engine for Terraria Rust (Desktop + Android arm64).
//!
//! Combines a zero-dependency, `#![forbid(unsafe_code)]` WebAssembly 1.0 MVP
//! interpreter (`wasm_vm`) with a Terraria Mod Host ABI (`abi`, `runtime`),
//! data-driven `.trmod` content packs (`manifest`, `loader`), and ready-to-run
//! built-in native Wasm mods (`builtin_mods`).

pub mod abi;
pub mod builtin_mods;
pub mod loader;
pub mod manifest;
pub mod runtime;
pub mod wasm_vm;
