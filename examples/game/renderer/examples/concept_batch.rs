//! Native, sequential facade and material synthesis for reusable GLB assets.
#[cfg(not(target_arch = "wasm32"))]
#[path = "concept_batch/batch.rs"]
mod batch;
#[cfg(not(target_arch = "wasm32"))]
#[path = "../src/concept.rs"]
mod concept;
#[cfg(not(target_arch = "wasm32"))]
#[path = "../src/facade_uv.rs"]
mod facade_uv;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    batch::main()
}

#[cfg(target_arch = "wasm32")]
fn main() {
    eprintln!("concept_batch requires a native host");
}
