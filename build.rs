//! Builds the app icon and name into rosier.exe on Windows, so Explorer, the
//! taskbar and the Start menu shortcut show them. Other systems take the icon
//! from the desktop entry (Linux) or the app bundle (macOS).

fn main() {
    println!("cargo:rerun-if-changed=assets/rosier.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/rosier.ico");
        res.set("ProductName", "Rosier");
        // Explorer shows FileDescription as the app name in places like Task
        // Manager, so it is just the name; the tagline lives in the Start
        // menu shortcut and the desktop entry.
        res.set("FileDescription", "Rosier");
        if let Err(e) = res.compile() {
            // A missing resource compiler only costs the icon.
            println!("cargo:warning=could not embed the Windows icon: {e}");
        }
    }
}
