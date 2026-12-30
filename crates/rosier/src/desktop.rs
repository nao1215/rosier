//! Making rosier show up like any other app, in the app menu or Start menu,
//! with its icon and name.
//!
//! - Linux and FreeBSD: a desktop entry and PNG icons under `~/.local/share`
//!   (XDG_DATA_HOME), for this user only. If the binary moves, or an older
//!   rosier wrote a different entry, the entry is rewritten on the next start.
//!   Folders are not among its types, as claiming inode/directory made rosier
//!   the default for opening every folder.
//! - Windows: a Start menu shortcut for this user, and rosier among the apps
//!   Explorer offers under "Open with" for the files it shows, for this user
//!   (HKCU). No extension's default app is changed. Windows leaves that to the
//!   user, and Rosier is listed in Settings > Default apps to pick it. The
//!   icon itself is built into the exe (see build.rs).
//! - macOS: nothing at run time. An app is a `Rosier.app` bundle the user
//!   drops into Applications, and Finder and Launchpad pick it up from there
//!   (see `packaging/macos`).

use std::path::PathBuf;

/// Whether rosier can add itself to the app menu on this system.
pub fn supported() -> bool {
    cfg!(any(target_os = "linux", target_os = "freebsd", windows)) && !packaged()
}

/// Whether rosier came from the Microsoft Store.
pub fn from_store() -> bool {
    cfg!(windows) && packaged()
}

// The MSIX manifest owns the Start entry and Open with associations.
#[cfg(windows)]
#[expect(unsafe_code, reason = "a call of kernel32")]
fn packaged() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentPackageFullName(length: *mut u32, name: *mut u16) -> i32;
    }
    let mut length = 0;
    // SAFETY: a null buffer and a writable length query the required size.
    // ERROR_INSUFFICIENT_BUFFER means this process has a package identity.
    unsafe { GetCurrentPackageFullName(&mut length, std::ptr::null_mut()) == 122 }
}

/// Whether a system package installed this rosier. Linux packages put their own
/// menu entry under /usr.
#[cfg(not(windows))]
fn packaged() -> bool {
    cfg!(target_os = "linux")
        && std::env::current_exe().is_ok_and(|e| e.starts_with("/usr/"))
        && std::path::Path::new("/usr/share/applications/rosier.desktop").exists()
}

/// The program the menu entry starts. Run from an AppImage it is the AppImage
/// file itself (the running binary sits in a mount that goes away), otherwise
/// this binary.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn program() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(started_by(exe, std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR")))
}

/// `program` for the binary `exe`. The AppImage variables are also there when
/// another program's AppImage started this rosier, which then is not in its
/// mount.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn started_by(exe: PathBuf, image: Option<std::ffi::OsString>, mount: Option<std::ffi::OsString>) -> PathBuf {
    let ours = mount.is_some_and(|m| !m.is_empty() && exe.starts_with(m));
    image.filter(|p| ours && !p.is_empty()).map_or(exe, PathBuf::from)
}

/// Adds rosier to the app menu (or Start menu) for this user. Returns what was
/// written, which is nothing for a packaged rosier.
pub fn install() -> anyhow::Result<Vec<PathBuf>> {
    #[cfg(windows)]
    if packaged() {
        return Ok(Vec::new());
    }
    imp::install()
}

/// The file or folder a `file:` URL names, which is how macOS hands one over.
pub fn path_of_url(url: &str) -> Option<std::path::PathBuf> {
    let rest = url.strip_prefix("file://")?;
    // After the host, which is empty or "localhost".
    let path = &rest[rest.find('/')?..];
    Some(rosier_media::book::percent_decode(path).into())
}

/// Whether rosier was added before (so a moved binary can be fixed up).
pub fn installed() -> bool {
    imp::installed()
}

/// Brings the entry up to date, if rosier was added before.
///
/// It points the entry at this program when the one it names is gone, and
/// rewrites what an older rosier wrote. It is cheap and runs once at start.
pub fn refresh() {
    #[cfg(windows)]
    if packaged() {
        return;
    }
    if installed() {
        imp::refresh();
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod imp {
    use std::path::{Path, PathBuf};

    use crate::dirs::data_home as data_dir;

    fn entry_path() -> Option<PathBuf> {
        data_dir().map(|d| d.join("applications/rosier.desktop"))
    }

    fn entry(exe: &Path) -> String {
        use crate::i18n::{LANGS, t_in};
        let mut e = String::from("[Desktop Entry]\nType=Application\nName=Rosier\n");
        // Untranslated keys first, then one line per language (ja, zh_CN, …).
        e += &format!("GenericName={}\n", t_in(0, "app.generic"));
        e += &format!("Comment={}\n", t_in(0, "app.description"));
        for (i, (code, _, _)) in LANGS.iter().enumerate().skip(1) {
            let loc = code.replace('-', "_");
            e += &format!("GenericName[{loc}]={}\n", t_in(i, "app.generic"));
            e += &format!("Comment[{loc}]={}\n", t_in(i, "app.description"));
        }
        e += &format!(
            "Exec=\"{}\" %F\nIcon=rosier\nTerminal=false\nCategories=Graphics;Viewer;Photography;\n\
             MimeType=image/jpeg;image/png;image/apng;image/webp;image/gif;video/mp4;video/x-matroska;video/webm;\n\
             StartupWMClass=rosier\n",
            exe.display()
        );
        e
    }

    /// Icon sizes written into the hicolor theme. They are PNG only, as some
    /// menus and panels never look at SVG icons.
    const PNG_SIZES: [u32; 8] = [16, 22, 24, 32, 48, 64, 128, 256];

    pub fn install() -> anyhow::Result<Vec<PathBuf>> {
        let data = data_dir().ok_or_else(|| anyhow::anyhow!("cannot find the user data directory"))?;
        let written = write_files(&data, &super::program()?)?;
        refresh_caches(&data);
        Ok(written)
    }

    /// Rewrites the entry when it differs from what this rosier writes (see
    /// `rewrite_target`), then refreshes the menu caches, which also rebuilds
    /// mimeinfo.cache from it.
    ///
    /// The user's mimeapps.list is never touched, so a default they chose
    /// themselves stays.
    pub fn refresh() {
        let (Some(data), Ok(current)) = (data_dir(), super::program()) else { return };
        if refresh_entry(&data, &current) {
            refresh_caches(&data);
        }
    }

    /// Rewrites the entry under `data` if it needs it (see `rewrite_target`).
    /// True when it did.
    fn refresh_entry(data: &Path, current: &Path) -> bool {
        rewrite_target(&data.join("applications/rosier.desktop"), current)
            .is_some_and(|exe| write_entry(data, &exe).is_ok())
    }

    /// Makes the desktop look at its icons and menus again. Desktops cache
    /// them, a newer directory time makes them look again, and the tools
    /// refresh where they exist.
    fn refresh_caches(data: &Path) {
        let hicolor = data.join("icons/hicolor");
        let _ = std::fs::File::open(&hicolor).and_then(|d| d.set_modified(std::time::SystemTime::now()));
        let _ = std::process::Command::new("gtk-update-icon-cache").args(["-f", "-t"]).arg(&hicolor).output();
        let _ = std::process::Command::new("update-desktop-database").arg(data.join("applications")).output();
        let _ = std::process::Command::new("kbuildsycoca6").output();
        let _ = std::process::Command::new("xdg-desktop-menu").arg("forceupdate").output();
    }

    /// Writes the icons and the desktop entry for `exe` under `data`.
    fn write_files(data: &Path, exe: &Path) -> anyhow::Result<Vec<PathBuf>> {
        let hicolor = data.join("icons/hicolor");
        let app_dir = data.join("applications");
        std::fs::create_dir_all(&app_dir)?;
        let mut written = Vec::new();
        // Drop the SVG an older rosier wrote; the PNGs below replace it.
        let _ = std::fs::remove_file(hicolor.join("scalable/apps/rosier.svg"));
        let master = image::load_from_memory(include_bytes!("../assets/rosier-1024.png"))?;
        for side in PNG_SIZES {
            let dir = hicolor.join(format!("{side}x{side}/apps"));
            std::fs::create_dir_all(&dir)?;
            let png = dir.join("rosier.png");
            master.resize_exact(side, side, image::imageops::FilterType::Lanczos3).save(&png)?;
            written.push(png);
        }
        written.push(write_entry(data, exe)?);
        Ok(written)
    }

    /// Writes the desktop entry for `exe` under `data`.
    fn write_entry(data: &Path, exe: &Path) -> anyhow::Result<PathBuf> {
        let app_dir = data.join("applications");
        std::fs::create_dir_all(&app_dir)?;
        let desktop = app_dir.join("rosier.desktop");
        std::fs::write(&desktop, entry(exe))?;
        Ok(desktop)
    }

    pub fn installed() -> bool {
        entry_path().is_some_and(|p| p.exists())
    }

    /// The program the entry at `path` should be written for, if it needs
    /// rewriting. None when the entry already reads exactly as this rosier
    /// writes it, or there is none.
    ///
    /// It is the one the entry names while that still exists, otherwise
    /// `current`. Another copy merely running, such as a second build, does not
    /// take the entry over.
    fn rewrite_target(path: &Path, current: &Path) -> Option<PathBuf> {
        let text = std::fs::read_to_string(path).ok()?;
        let exe = exec_path(&text).filter(|p| p.exists()).unwrap_or_else(|| current.to_path_buf());
        (text != entry(&exe)).then_some(exe)
    }

    /// The program path in an entry's `Exec="<path>" %F` line.
    fn exec_path(entry: &str) -> Option<PathBuf> {
        let line = entry.lines().find_map(|l| l.strip_prefix("Exec="))?;
        let quoted = line.strip_prefix('"')?;
        Some(PathBuf::from(&quoted[..quoted.find('"')?]))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn entry_quotes_the_exe_and_names_the_app() {
            let e = entry(Path::new("/opt/my apps/rosier"));
            assert!(e.contains("Exec=\"/opt/my apps/rosier\" %F"));
            assert!(e.contains("Name=Rosier\n"));
            assert!(e.contains("StartupWMClass=rosier\n"));
            assert!(e.contains("Comment[ja]="), "the description is translated");
            assert_eq!(exec_path(&e), Some(PathBuf::from("/opt/my apps/rosier")));
            assert_eq!(exec_path("Name=x\n"), None);
        }

        /// The entry used to claim inode/directory, which made rosier the
        /// default for opening any folder (xdg-open, browsers, "show in
        /// folder") wherever mimeapps.list names no default.
        #[test]
        fn entry_does_not_claim_folders() {
            let e = entry(Path::new("/usr/bin/rosier"));
            let mime = e.lines().find_map(|l| l.strip_prefix("MimeType=")).unwrap();
            assert!(!mime.split(';').any(|m| m == "inode/directory"), "{mime}");
            assert!(mime.contains("image/jpeg;") && mime.contains("video/mp4;"), "{mime}");
        }

        #[test]
        fn writes_icons_and_an_entry_that_goes_stale_when_the_program_moves() {
            let data = rosier_media::test_dir::TempDir::new("desktop");
            let exe = data.join("bin/rosier");
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(&exe, b"").unwrap();
            let written = write_files(&data, &exe).unwrap();
            assert_eq!(written.len(), PNG_SIZES.len() + 1);
            let icon = image::open(data.join("icons/hicolor/48x48/apps/rosier.png")).unwrap();
            assert_eq!((icon.width(), icon.height()), (48, 48));
            let desktop = data.join("applications/rosier.desktop");
            // Up to date: nothing to rewrite.
            assert_eq!(rewrite_target(&desktop, &exe), None);
            // The program is gone: the entry is rewritten for the one running.
            std::fs::remove_file(&exe).unwrap();
            let current = data.join("bin/rosier-new");
            assert_eq!(rewrite_target(&desktop, &current), Some(current));
            assert_eq!(rewrite_target(&data.join("missing.desktop"), &exe), None);
        }

        /// An entry an older rosier wrote (here, still claiming folders) is
        /// brought up to date on the next start, pointing at the program it
        /// already names. One for a program that is gone points at this one.
        #[test]
        fn an_entry_written_by_an_older_rosier_is_rewritten() {
            let data = rosier_media::test_dir::TempDir::new("desktop-old");
            let (exe, running) = (data.join("bin/rosier"), data.join("dev/rosier"));
            for p in [&exe, &running] {
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, b"").unwrap();
            }
            write_files(&data, &exe).unwrap();
            let desktop = data.join("applications/rosier.desktop");
            assert_eq!(rewrite_target(&desktop, &running), None, "up to date: left alone");
            let old = entry(&exe).replace("MimeType=", "MimeType=inode/directory;");
            std::fs::write(&desktop, &old).unwrap();
            let target = rewrite_target(&desktop, &running);
            assert_eq!(target.as_deref(), Some(exe.as_path()), "rewritten for the program it names");
            assert!(refresh_entry(&data, &running));
            assert!(!refresh_entry(&data, &running), "nothing left to rewrite");
            let now = std::fs::read_to_string(&desktop).unwrap();
            assert!(!now.contains("inode/directory"), "{now}");
            assert_eq!(rewrite_target(&desktop, &running), None);
            std::fs::remove_file(&exe).unwrap();
            assert_eq!(rewrite_target(&desktop, &running).as_deref(), Some(running.as_path()));
            assert_eq!(rewrite_target(&data.join("missing.desktop"), &running), None);
        }
    }
}

/// The ProgID the "Open with" entries name.
#[cfg(any(windows, test))]
const PROG_ID: &str = "Rosier.Media";

/// Where the command that opens a file with rosier is kept, under HKCU.
#[cfg(any(windows, test))]
const OPEN_COMMAND_KEY: &str = r"Software\Classes\Rosier.Media\shell\open\command";

/// The registry values, under HKCU, that put rosier in Explorer's "Open with"
/// for the files it shows, as (key, value name, data). An empty name is the
/// key's default value.
///
/// - A ProgID, Rosier.Media, whose open command passes the file to `exe`.
/// - Each extension's OpenWithProgids naming it, for the "Open with" menu.
/// - Applications\rosier.exe with its SupportedTypes, which names the app
///   in the "Open with" list and the "How do you want to open" dialog.
/// - Capabilities registered under RegisteredApplications, which lists
///   Rosier in Settings > Default apps.
#[cfg(any(windows, test))]
fn open_with_values(exe: &std::path::Path, description: &str) -> Vec<(String, String, String)> {
    let exe_text = exe.display().to_string();
    let command = format!("\"{exe_text}\" \"%1\"");
    // The exe's file name, split by hand so the tests on Linux read a
    // Windows path the same way.
    let app = exe_text.rsplit(['\\', '/']).next().filter(|n| !n.is_empty()).unwrap_or("rosier.exe");
    let classes = r"Software\Classes";
    let capabilities = r"Software\Rosier\Capabilities";
    let v = |k: String, n: &str, d: String| (k, n.to_string(), d);
    let mut values = vec![
        v(format!(r"{classes}\{PROG_ID}"), "", "Rosier".into()),
        v(format!(r"{classes}\{PROG_ID}\DefaultIcon"), "", format!("\"{exe_text}\",0")),
        v(OPEN_COMMAND_KEY.into(), "", command.clone()),
        v(format!(r"{classes}\Applications\{app}"), "FriendlyAppName", "Rosier".into()),
        v(format!(r"{classes}\Applications\{app}\shell\open\command"), "", command),
        v(capabilities.into(), "ApplicationName", "Rosier".into()),
        v(capabilities.into(), "ApplicationDescription", description.into()),
        v(r"Software\RegisteredApplications".into(), "Rosier", capabilities.into()),
    ];
    for ext in rosier_media::media::open_with_extensions() {
        values.push(v(format!(r"{classes}\.{ext}\OpenWithProgids"), PROG_ID, String::new()));
        values.push(v(format!(r"{classes}\Applications\{app}\SupportedTypes"), &format!(".{ext}"), String::new()));
        values.push(v(format!(r"{capabilities}\FileAssociations"), &format!(".{ext}"), PROG_ID.into()));
    }
    values
}

/// Whether any "Open with" entry for `exe` is missing, asking `has(key, name)`
/// of each. It is for one registered by a rosier that knew fewer file types.
#[cfg(any(windows, test))]
fn open_with_missing(exe: &std::path::Path, has: impl Fn(&str, &str) -> bool) -> bool {
    open_with_values(exe, "").iter().any(|(key, name, _)| !has(key, name))
}

/// What a Windows install writes besides the shortcut.
#[cfg(any(windows, test))]
const OPEN_WITH_KEY: &str = r"HKEY_CURRENT_USER\Software\Classes\Rosier.Media";

/// Makes the Start menu shortcut and registers "Open with", each whether or not
/// the other worked. Fails when either failed, saying what was written.
///
/// PowerShell may be blocked, or the Start menu folder not writable, while the
/// registry for this user is.
#[cfg(any(windows, test))]
fn install_both(
    shortcut: impl FnOnce() -> anyhow::Result<PathBuf>,
    open_with: impl FnOnce() -> std::io::Result<()>,
) -> anyhow::Result<Vec<PathBuf>> {
    let shortcut = shortcut();
    let open_with = open_with().map(|()| PathBuf::from(OPEN_WITH_KEY));
    match (shortcut, open_with) {
        (Ok(lnk), Ok(key)) => Ok(vec![lnk, key]),
        (Err(e), Ok(key)) => {
            Err(e.context(format!("the Start menu shortcut was not made ({} was written)", key.display())))
        }
        (Ok(lnk), Err(e)) => {
            Err(anyhow::Error::from(e)
                .context(format!("\"Open with\" was not registered ({} was written)", lnk.display())))
        }
        (Err(e), Err(reg)) => {
            Err(e.context(format!("neither the Start menu shortcut nor \"Open with\" was written ({reg})")))
        }
    }
}

/// The program an open command (`"C:\...\rosier.exe" "%1"`) starts.
#[cfg(any(windows, test))]
fn command_exe(command: &str) -> Option<std::path::PathBuf> {
    let rest = command.strip_prefix('"')?;
    Some(rest[..rest.find('"')?].into())
}

#[cfg(windows)]
mod imp {
    use std::path::PathBuf;

    fn shortcut_path() -> Option<PathBuf> {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs\Rosier.lnk"))
    }

    /// Single quotes for a PowerShell string literal.
    fn ps_quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "''"))
    }

    pub fn install() -> anyhow::Result<Vec<PathBuf>> {
        let exe = std::env::current_exe()?;
        super::install_both(|| write_shortcut(&exe), || register_open_with(&exe))
    }

    fn write_shortcut(exe: &std::path::Path) -> anyhow::Result<PathBuf> {
        let lnk = shortcut_path().ok_or_else(|| anyhow::anyhow!("cannot find the Start menu folder"))?;
        write_shortcut_at(lnk, exe)
    }

    fn write_shortcut_at(lnk: PathBuf, exe: &std::path::Path) -> anyhow::Result<PathBuf> {
        let dir = exe.parent().map_or_default(|p| p.display().to_string());
        // WScript.Shell makes .lnk files without any extra dependency. The
        // icon comes from the exe's own resources.
        let script = format!(
            "$s = (New-Object -ComObject WScript.Shell).CreateShortcut({lnk}); $s.TargetPath = {exe}; \
             $s.WorkingDirectory = {dir}; $s.IconLocation = {icon}; $s.Description = {desc}; $s.Save()",
            lnk = ps_quote(&lnk.display().to_string()),
            exe = ps_quote(&exe.display().to_string()),
            dir = ps_quote(&dir),
            icon = ps_quote(&format!("{},0", exe.display())),
            desc = ps_quote(crate::i18n::t("app.description")),
        );
        powershell(&script)?;
        Ok(lnk)
    }

    /// Runs `script` and gives what it printed.
    ///
    /// The viewer has let go of its console (`close_own_console`), so
    /// powershell, a console program, would get a window of its own.
    fn powershell(script: &str) -> anyhow::Result<String> {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()?;
        anyhow::ensure!(out.status.success(), "powershell: {}", String::from_utf8_lossy(&out.stderr));
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    #[cfg(test)]
    #[test]
    fn the_shortcut_opens_this_program_from_its_own_folder() {
        let dir = rosier_media::test_dir::TempDir::new("it's a menu");
        let exe = dir.join("rosier.exe");
        std::fs::write(&exe, b"").unwrap();
        let lnk = write_shortcut_at(dir.join("Rosier.lnk"), &exe).unwrap();
        let said = powershell(&format!(
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
             $s = (New-Object -ComObject WScript.Shell).CreateShortcut({}); $s.TargetPath; $s.WorkingDirectory",
            ps_quote(&lnk.display().to_string())
        ))
        .unwrap();
        // The temporary folder can be named in its short form (RUNNER~1),
        // which the shortcut may spell out.
        let real = |p: &std::path::Path| std::fs::canonicalize(p).unwrap();
        let lines: Vec<PathBuf> = said.lines().map(|l| real(l.trim().as_ref())).collect();
        assert_eq!(lines, [real(&exe), real(&dir)]);
    }

    fn register_open_with(exe: &std::path::Path) -> std::io::Result<()> {
        for (key, name, data) in super::open_with_values(exe, crate::i18n::t("app.description")) {
            reg::set(&key, &name, &data)?;
        }
        // Explorer reads the associations again.
        reg::associations_changed();
        Ok(())
    }

    pub fn installed() -> bool {
        shortcut_path().is_some_and(|p| p.exists()) || reg::get(super::OPEN_COMMAND_KEY, "").is_some()
    }

    /// Registers "Open with" for a rosier added before it was offered, and
    /// points the entries at this program when the one they name is gone.
    ///
    /// The shortcut is made again then too. Reading where a .lnk points would
    /// need COM, so a missing program is the sign.
    pub fn refresh() {
        let Ok(exe) = std::env::current_exe() else { return };
        match reg::get(super::OPEN_COMMAND_KEY, "").as_deref().and_then(super::command_exe) {
            // Registered and there: before an update it may have registered
            // fewer file types (Netpbm came later), so any missing are
            // added. Another rosier than this one may not open them.
            Some(named) if named.exists() => {
                let same = named.canonicalize().ok().zip(exe.canonicalize().ok()).is_some_and(|(a, b)| a == b);
                if same && super::open_with_missing(&named, |k, n| reg::get(k, n).is_some()) {
                    let _ = register_open_with(&named);
                }
            }
            Some(_) => {
                let _ = write_shortcut(&exe);
                let _ = register_open_with(&exe);
            }
            None => {
                let _ = register_open_with(&exe);
            }
        }
    }

    /// The few registry calls this needs, straight from advapi32 and shell32.
    #[expect(unsafe_code, reason = "the binding to the registry")]
    mod reg {
        use std::ffi::c_void;
        use std::ptr::{null, null_mut};

        type Hkey = isize;
        /// HKEY_CURRENT_USER, sign-extended as Windows defines it.
        const HKEY_CURRENT_USER: Hkey = 0x8000_0001_u32 as i32 as isize;
        const REG_SZ: u32 = 1;
        const RRF_RT_REG_SZ: u32 = 2;
        const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;

        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn RegSetKeyValueW(
                key: Hkey,
                sub: *const u16,
                name: *const u16,
                kind: u32,
                data: *const c_void,
                len: u32,
            ) -> i32;
            fn RegGetValueW(
                key: Hkey,
                sub: *const u16,
                name: *const u16,
                flags: u32,
                kind: *mut u32,
                data: *mut c_void,
                len: *mut u32,
            ) -> i32;
        }

        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SHChangeNotify(event: i32, flags: u32, a: *const c_void, b: *const c_void);
        }

        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(Some(0)).collect()
        }

        /// Sets a string value under HKCU, making the key if needed.
        pub fn set(key: &str, name: &str, data: &str) -> std::io::Result<()> {
            let (k, n, d) = (wide(key), wide(name), wide(data));
            let len = u32::try_from(d.len() * 2).map_err(std::io::Error::other)?;
            // SAFETY: every pointer is to a NUL-terminated UTF-16 buffer that
            // outlives the call, and len is the data's size in bytes.
            let status =
                unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), REG_SZ, d.as_ptr().cast(), len) };
            if status == 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(status)) }
        }

        /// A string value under HKCU, or None when there is none.
        pub fn get(key: &str, name: &str) -> Option<String> {
            let (k, n) = (wide(key), wide(name));
            let mut len = 0_u32;
            // SAFETY: the first call only asks for the size; the second gets
            // a buffer of that size.
            let status = unsafe {
                RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), &mut len)
            };
            if status != 0 {
                return None;
            }
            let mut buf = vec![0_u16; (len as usize).div_ceil(2)];
            // SAFETY: buf holds len bytes, as the first call asked for.
            let status = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    k.as_ptr(),
                    n.as_ptr(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    buf.as_mut_ptr().cast(),
                    &mut len,
                )
            };
            if status != 0 {
                return None;
            }
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]))
        }

        pub fn associations_changed() {
            // SAFETY: SHCNE_ASSOCCHANGED takes no items.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, 0, null(), null()) }
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "freebsd", windows)))]
mod imp {
    use std::path::PathBuf;

    pub fn install() -> anyhow::Result<Vec<PathBuf>> {
        anyhow::bail!("on macOS, put Rosier.app in the Applications folder instead")
    }

    pub fn installed() -> bool {
        false
    }

    pub fn refresh() {}
}

#[cfg(test)]
mod open_with_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn an_older_registration_missing_a_file_type_is_found() {
        let exe = std::path::Path::new(r"C:\Apps\rosier.exe");
        let all: Vec<(String, String)> = open_with_values(exe, "").into_iter().map(|(k, n, _)| (k, n)).collect();
        let has_all = |k: &str, n: &str| all.iter().any(|(a, b)| a == k && b == n);
        assert!(!open_with_missing(exe, has_all));
        // One registered before .pam was opened: missing.
        let older = |k: &str, n: &str| has_all(k, n) && !k.contains(".pam") && !n.contains(".pam");
        assert!(open_with_missing(exe, older));
    }

    #[test]
    fn open_with_names_the_exe_and_every_extension() {
        let exe = Path::new(r"C:\Program Files\rosier\rosier.exe");
        let values = open_with_values(exe, "Photos and videos");
        let get =
            |key: &str, name: &str| values.iter().find(|(k, n, _)| k == key && n == name).map(|(_, _, d)| d.as_str());
        let command = get(OPEN_COMMAND_KEY, "").unwrap();
        assert_eq!(command, r#""C:\Program Files\rosier\rosier.exe" "%1""#);
        assert_eq!(command_exe(command).as_deref(), Some(exe));
        assert_eq!(get(r"Software\Classes\Applications\rosier.exe\shell\open\command", ""), Some(command));
        assert_eq!(get(r"Software\Classes\.heic\OpenWithProgids", PROG_ID), Some(""));
        assert_eq!(get(r"Software\Classes\Applications\rosier.exe\SupportedTypes", ".mp4"), Some(""));
        assert_eq!(get(r"Software\Rosier\Capabilities\FileAssociations", ".jpg"), Some(PROG_ID));
        assert_eq!(get(r"Software\RegisteredApplications", "Rosier"), Some(r"Software\Rosier\Capabilities"));
        assert_eq!(get(r"Software\Classes\.zip\OpenWithProgids", PROG_ID), None, "zip stays with archivers");
        // No extension's default is set: only OpenWithProgids under it.
        assert!(
            values.iter().all(|(k, n, _)| !(k.starts_with(r"Software\Classes\.") && n.is_empty())),
            "an extension's default value is the user's choice"
        );
    }

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    #[test]
    fn the_menu_entry_starts_rosiers_own_appimage_alone() {
        let some = |s: &str| Some(std::ffi::OsString::from(s));
        let inside = PathBuf::from("/tmp/.mount_rosier/usr/bin/rosier");
        assert_eq!(
            started_by(inside, some("/home/u/rosier.AppImage"), some("/tmp/.mount_rosier")),
            Path::new("/home/u/rosier.AppImage")
        );
        let plain = PathBuf::from("/home/u/bin/rosier");
        assert_eq!(started_by(plain.clone(), some("/home/u/Files.AppImage"), some("/tmp/.mount_Files")), plain);
        assert_eq!(started_by(plain.clone(), None, None), plain);
    }

    #[test]
    fn command_exe_reads_the_quoted_program() {
        assert_eq!(command_exe(r#""D:\apps\rosier.exe" "%1""#), Some(r"D:\apps\rosier.exe".into()));
        assert_eq!(command_exe(r"D:\apps\rosier.exe %1"), None);
        assert_eq!(command_exe(r#""unterminated"#), None);
    }

    #[test]
    fn open_with_is_registered_when_the_shortcut_fails() {
        let mut registered = false;
        let res = install_both(
            || Err(anyhow::anyhow!("powershell: blocked")),
            || {
                registered = true;
                Ok(())
            },
        );
        assert!(registered, "the registry is written all the same");
        let msg = format!("{:#}", res.unwrap_err());
        assert!(
            msg.contains("shortcut was not made") && msg.contains("Rosier.Media") && msg.contains("blocked"),
            "{msg}"
        );
        // And the other way round.
        let lnk = PathBuf::from(r"C:\Users\u\Start Menu\Rosier.lnk");
        let res = install_both(|| Ok(lnk.clone()), || Err(std::io::Error::other("denied")));
        let msg = format!("{:#}", res.unwrap_err());
        assert!(msg.contains("was not registered") && msg.contains("Rosier.lnk") && msg.contains("denied"), "{msg}");
        let both = install_both(|| Ok(lnk.clone()), || Ok(())).unwrap();
        assert_eq!(both, vec![lnk, PathBuf::from(OPEN_WITH_KEY)]);
    }
}

#[cfg(test)]
mod finder_tests {
    use super::*;

    /// The Finder offers rosier for every file it reads, as Explorer does.
    #[test]
    fn the_mac_app_names_every_file_rosier_opens() {
        let plist = include_str!("../../../packaging/macos/Info.plist");
        let missing: Vec<_> = rosier_media::media::open_with_extensions()
            .into_iter()
            .filter(|ext| !plist.contains(&format!("<string>{ext}</string>")))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        // Plain archives are left to the programs that unpack them.
        assert!(!plist.contains("<string>zip</string>"));
        assert!(plist.contains("Alternate") && !plist.contains("Owner") && !plist.contains("Default<"));
    }

    #[test]
    fn a_file_url_names_its_path() {
        let path = |url| path_of_url(url).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(path("file:///Users/me/a%20b/%E7%B5%B5.jpg"), Some("/Users/me/a b/絵.jpg".into()));
        assert_eq!(path("file://localhost/tmp/x.png"), Some("/tmp/x.png".into()));
        assert_eq!(path("https://example.com/x.png"), None);
        assert_eq!(path("file://"), None);
    }
}
