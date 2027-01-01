#![cfg(target_os = "android")]

use gpui_mobile::{
    android::{self, jni},
    gpui::Application,
};

/// android-activity calls this Rust entry point on the native thread.
#[expect(unsafe_code, reason = "android-activity looks up the unique android_main symbol")]
#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
    android::init_logger();
    jni::install_panic_hook();
    jni::init_platform(&app);
    let Some(platform) = jni::shared_platform() else {
        log::error!("No Android platform after initialization");
        return;
    };
    Application::with_platform(platform.into_rc()).run(|cx| {
        rosier_ui::open(cx, || log::info!("Rosier started."));
    });
}
