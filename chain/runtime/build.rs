// SPDX-License-Identifier: GPL-3.0-or-later
//! Builds the runtime's wasm blob.
//!
//! `SKIP_WASM_BUILD=1` skips it, which is how the pallet test suites keep their build time down.

fn main() {
    #[cfg(feature = "std")]
    substrate_wasm_builder::WasmBuilder::new()
        .with_current_project()
        .export_heap_base()
        .import_memory()
        .build();
}
