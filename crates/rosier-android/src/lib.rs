#![cfg(target_os = "android")]

use std::ffi::c_void;

/// NativeActivity's entry point from android/native_activity.h.
#[expect(unsafe_code, reason = "NativeActivity looks up this library's only entry point by name")]
#[unsafe(export_name = "ANativeActivity_onCreate")]
pub extern "C" fn on_create(_activity: *mut c_void, _saved_state: *mut c_void, _size: usize) {}
