//! Which of Vulkan and GL gpui uses on Linux, and how soon it starts.
//!
//! gpui tries Vulkan first and falls back to GL. It has no setting for either,
//! so rosier decides through the environment their loaders read.
//!
//! With no GPU, Mesa's llvmpipe Vulkan passes gpui's surface test, but on a bare
//! X server (Xvfb, as AppImageHub's check uses) the window stays black.
//! llvmpipe's GL draws it, so there the Vulkan loader is pointed at no driver.
//! wgpu's GL goes through EGL, so Vulkan stays when libEGL is missing. Hiding
//! it then would leave no backend, and the window would not open.
//!
//! With a GPU, gpui 0.3 starts GL as well, though it then draws with Vulkan.
//! That took 30 ms of the 135 ms from launch to a photo. GL is hidden while the
//! window opens when Vulkan has a GPU to draw with.

#![expect(unsafe_code, reason = "calls of the graphics libraries, and the environment they read")]

use std::ffi::{c_char, c_void};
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

/// Whether to point the Vulkan loader at no driver. `egl` is asked last, since
/// it opens a library.
fn should_hide_vulkan(drivers_chosen: bool, render_node: bool, egl: impl FnOnce() -> bool) -> bool {
    !drivers_chosen && !render_node && egl()
}

/// Whether libEGL, which wgpu's GL backend opens, can be loaded.
fn egl_loads() -> bool {
    // SAFETY: loading runs libEGL's initializers, which touch no state of
    // rosier's. The handle closes here, and wgpu opens libEGL again itself.
    unsafe { libloading::Library::new("libEGL.so.1") }.is_ok()
}

/// Whether `dir` holds a DRM render node (renderD128 and up). A GPU driver
/// creates one, while containers and VMs without a GPU have none.
fn has_render_node(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .is_ok_and(|entries| entries.flatten().any(|e| e.file_name().to_string_lossy().starts_with("renderD")))
}

/// What libEGL reads for where its drivers are listed.
const EGL_VAR: &str = "__EGL_VENDOR_LIBRARY_DIRS";
/// The other one it reads, set by hand by those who pick a driver.
const EGL_FILES_VAR: &str = "__EGL_VENDOR_LIBRARY_FILENAMES";
/// Set for the rosier started again because the window did not open without GL.
const WITH_GL: &str = "ROSIER_WITH_GL";

/// The answer to come from `look_for_vulkan`.
pub struct Vulkan(Option<std::thread::JoinHandle<bool>>);

/// Looks on a thread of its own for a GPU that Vulkan draws with.
///
/// It takes about 20 ms, while the main thread reads the fonts. The drivers it
/// loads stay loaded, and gpui finds them there.
pub fn look_for_vulkan() -> Vulkan {
    let chosen = [EGL_VAR, EGL_FILES_VAR, WITH_GL].iter().any(|v| std::env::var_os(v).is_some());
    Vulkan((!chosen).then(|| std::thread::spawn(vulkan_has_gpu)))
}

impl Vulkan {
    /// Hides GL when Vulkan has a GPU. Call right before the window opens.
    pub fn hide_gl(self) -> HiddenGl {
        let gpu = self.0.is_some_and(|look| look.join().unwrap_or(false));
        if gpu {
            // SAFETY: no thread of rosier's changes the environment, and Rust
            // code reads it under a lock of the standard library's. C code that
            // reads it at this moment sees the list with or without the new
            // entry, as setenv leaves the strings and the old list in place.
            unsafe { std::env::set_var(EGL_VAR, "/dev/null") };
        }
        HiddenGl(gpu)
    }
}

/// Whether GL is hidden from gpui.
pub struct HiddenGl(bool);

impl HiddenGl {
    /// Takes the setting back once the window has opened, so that no program
    /// rosier starts later inherits it.
    ///
    /// When it has not (a GPU that cannot draw on this display), starts rosier
    /// again with GL, as libEGL reads its drivers only once.
    pub fn show_again(self, opened: bool) {
        if !self.0 {
            return;
        }
        // SAFETY: as in `hide_gl`. unsetenv only moves the entries together.
        unsafe { std::env::remove_var(EGL_VAR) };
        if !opened && let Ok(exe) = std::env::current_exe() {
            use std::os::unix::process::CommandExt as _;
            log::warn!("no window with Vulkan alone: starting again with GL");
            let error = std::process::Command::new(exe).args(std::env::args_os().skip(1)).env(WITH_GL, "1").exec();
            log::error!("could not start again: {error}");
        }
    }
}

/// VkInstanceCreateInfo. All zeros but `kind` asks for no layers or extensions.
#[repr(C)]
struct InstanceCreateInfo {
    kind: i32,
    next: *const c_void,
    flags: u32,
    app: *const c_void,
    layers: u32,
    layer_names: *const *const c_char,
    extensions: u32,
    extension_names: *const *const c_char,
}

/// The start of VkPhysicalDeviceProperties, which is 824 bytes long.
#[repr(C, align(8))]
struct DeviceProperties {
    api: u32,
    driver: u32,
    vendor: u32,
    device: u32,
    kind: i32,
    rest: [u32; 251],
}

/// Whether Vulkan lists a device that is not drawn by the CPU. False when
/// anything goes wrong, which leaves GL as it is.
fn vulkan_has_gpu() -> bool {
    type Handle = *mut c_void;
    type Create = unsafe extern "C" fn(*const InstanceCreateInfo, *const c_void, *mut Handle) -> i32;
    type Enumerate = unsafe extern "C" fn(Handle, *mut u32, *mut Handle) -> i32;
    type Properties = unsafe extern "C" fn(Handle, *mut DeviceProperties);
    const INSTANCE_CREATE_INFO: i32 = 1;
    const CPU: i32 = 4;
    // SAFETY: loading runs the initializers of the system's Vulkan loader, which
    // gpui loads next.
    let Ok(lib) = (unsafe { libloading::Library::new("libvulkan.so.1") }) else { return false };
    // Kept, with the instance below: letting go would unload the drivers.
    let lib = std::mem::ManuallyDrop::new(lib);
    // SAFETY: all three are in every version of the loader with these
    // signatures.
    let (Ok(create), Ok(enumerate), Ok(properties)) = (unsafe {
        (
            lib.get::<Create>(b"vkCreateInstance\0"),
            lib.get::<Enumerate>(b"vkEnumeratePhysicalDevices\0"),
            lib.get::<Properties>(b"vkGetPhysicalDeviceProperties\0"),
        )
    }) else {
        return false;
    };
    let null = std::ptr::null();
    let info = InstanceCreateInfo {
        kind: INSTANCE_CREATE_INFO,
        next: null,
        flags: 0,
        app: null,
        layers: 0,
        layer_names: std::ptr::null(),
        extensions: 0,
        extension_names: std::ptr::null(),
    };
    let mut instance = std::ptr::null_mut();
    let mut devices = [std::ptr::null_mut(); 16];
    let mut n = devices.len() as u32;
    // SAFETY: the structures are laid out as Vulkan's, `n` says how many devices
    // fit, and the loader may be called from any thread.
    unsafe {
        if create(&raw const info, null, &raw mut instance) != 0 {
            return false;
        }
        // Positive when there are more than fit.
        if enumerate(instance, &raw mut n, devices.as_mut_ptr()) < 0 {
            return false;
        }
        devices[..n as usize].iter().any(|&device| {
            let mut p = DeviceProperties { api: 0, driver: 0, vendor: 0, device: 0, kind: CPU, rest: [0; 251] };
            properties(device, &raw mut p);
            p.kind != CPU
        })
    }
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
        let dir = rosier_media::test_dir::TempDir::new("dri");
        assert!(!has_render_node(&dir));
        std::fs::write(dir.join("card0"), b"").unwrap();
        assert!(!has_render_node(&dir));
        std::fs::write(dir.join("renderD128"), b"").unwrap();
        assert!(has_render_node(&dir));
        assert!(!has_render_node(&dir.join("missing")));
    }

    /// Vulkan is only asked, whatever drivers this machine has, and one the user
    /// chose for EGL is left alone.
    #[test]
    fn the_look_for_vulkan_answers_and_leaves_the_environment() {
        let _ = vulkan_has_gpu();
        assert_eq!(size_of::<DeviceProperties>(), 1024, "room for the 824 bytes the driver writes");
        assert!(!Vulkan(None).hide_gl().0);
        assert!(std::env::var_os(EGL_VAR).is_none_or(|v| v != "/dev/null"));
    }
}
