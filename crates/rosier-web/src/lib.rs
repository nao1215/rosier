#![cfg(target_arch = "wasm32")]

/// Called by the browser after it instantiates the module.
#[expect(unsafe_code, reason = "the host looks up the single start export by name")]
#[unsafe(no_mangle)]
pub extern "C" fn start() {}
