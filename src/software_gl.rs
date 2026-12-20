//! Picks GL over software Vulkan on Linux machines with no GPU.
//!
//! gpui tries Vulkan first. With no GPU, Mesa's llvmpipe Vulkan passes
//! gpui's surface test, but on a bare X server (Xvfb, as AppImageHub's
//! check uses) the window stays black. llvmpipe's GL draws it. gpui has no
//! setting for the backend, so the Vulkan loader is pointed at no driver
//! and wgpu falls back to GL. wgpu's GL goes through EGL, so Vulkan stays
//! when libEGL is missing. Hiding it then would leave no backend, and the
//! window would not open.

use std::path::Path;

/// Environment variables the Vulkan loader reads for its driver list.
const LOADER_VARS: [&str; 2] = ["VK_ICD_FILENAMES", "VK_DRIVER_FILES"];

/// Hides Vulkan when the machine has no GPU render node, libEGL loads and
/// the user has not chosen drivers. Call before any thread starts.
pub fn prefer_gl_without_gpu() {
    let chosen = LOADER_VARS.iter().any(|v| std::env::var_os(v).is_some());
    if !should_hide_vulkan(chosen, has_render_node(Path::new("/dev/dri")), egl_loads) {
        return;
    }
    log::info!("no GPU render node: using GL instead of software Vulkan");
    for var in LOADER_VARS {
        // SAFETY: main calls this before it starts any thread.
        unsafe { std::env::set_var(var, "/dev/null") };
    }
}

/// `egl` is asked last, since it opens a library.
fn should_hide_vulkan(drivers_chosen: bool, render_node: bool, egl: impl FnOnce() -> bool) -> bool {
    !drivers_chosen && !render_node && egl()
}

/// True when libEGL, which wgpu's GL backend opens, can be loaded.
fn egl_loads() -> bool {
    // SAFETY: loading runs libEGL's initializers, which touch no state of
    // rosier's. The handle closes here, and wgpu opens libEGL again itself.
    unsafe { libloading::Library::new("libEGL.so.1") }.is_ok()
}

/// True when `dir` holds a DRM render node (renderD128 and up). A GPU driver
/// creates one; containers and VMs without a GPU have none.
fn has_render_node(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .is_ok_and(|entries| entries.flatten().any(|e| e.file_name().to_string_lossy().starts_with("renderD")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_vulkan_only_without_a_gpu_or_a_user_choice_and_with_egl() {
        assert!(should_hide_vulkan(false, false, || true));
        assert!(!should_hide_vulkan(false, false, || false));
        assert!(!should_hide_vulkan(false, true, || true));
        assert!(!should_hide_vulkan(true, false, || true));
        assert!(!should_hide_vulkan(true, true, || true));
    }

    #[test]
    fn opens_egl_only_when_the_rest_would_hide_vulkan() {
        let never = || -> bool { panic!("libEGL opened") };
        assert!(!should_hide_vulkan(true, false, never));
        assert!(!should_hide_vulkan(false, true, never));
    }

    #[test]
    fn finds_render_nodes() {
        let dir = std::env::temp_dir().join(format!("rosier-dri-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!has_render_node(&dir));
        std::fs::write(dir.join("card0"), b"").unwrap();
        assert!(!has_render_node(&dir));
        std::fs::write(dir.join("renderD128"), b"").unwrap();
        assert!(has_render_node(&dir));
        assert!(!has_render_node(&dir.join("missing")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
