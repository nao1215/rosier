//! Unwind boundaries around synchronous, untrusted-file decoders.
//!
//! A guard belongs on the thread doing the decode, not around spawning or
//! awaiting it. It cannot catch native faults, aborts, or allocation failure.

use std::cell::Cell;
use std::panic::{UnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Once;

thread_local! {
    static GUARDED: Cell<bool> = const { Cell::new(false) };
}

/// Distinguishes a caught unwind from an ordinary decoder error.
#[derive(Debug)]
pub struct DecoderPanic(pub(crate) String);

impl std::fmt::Display for DecoderPanic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "decoder panic: {}", self.0)
    }
}

impl std::error::Error for DecoderPanic {}

/// Runs `decode` and turns a panic in it into an error, dropping the failed
/// decoder's local state.
///
/// Callers must not reuse partially modified decoder state after a failure, so
/// shared archive decoders reject poisoned mutexes.
pub fn guard<T>(path: &Path, decode: impl FnOnce() -> anyhow::Result<T> + UnwindSafe) -> anyhow::Result<T> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // Install once, never swap hooks around individual decodes: other
            // workers may panic at the same time. Unrelated panics keep the
            // application's original diagnostics.
            if !GUARDED.try_with(Cell::get).unwrap_or(false) {
                previous(info);
            }
        }));
    });
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            GUARDED.set(self.0);
        }
    }
    let reset = Reset(GUARDED.replace(true));
    let result = catch_unwind(decode);
    drop(reset);
    match result {
        Ok(result) => result,
        Err(payload) => {
            let message = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("non-string panic payload");
            // Both the path and message are escaped, so a filename or panic
            // containing line breaks still produces just one log record.
            let error = DecoderPanic(message.escape_debug().to_string());
            log::error!("{path:?}: {error}");
            Err(error.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_normal_errors_are_preserved() {
        assert_eq!(guard(Path::new("ok"), || Ok(42)).unwrap(), 42);
        let error = guard::<()>(Path::new("bad"), || anyhow::bail!("invalid header")).unwrap_err();
        assert_eq!(error.to_string(), "invalid header");
        assert!(error.downcast_ref::<DecoderPanic>().is_none());
    }

    #[test]
    fn panic_payloads_become_errors_and_restore_the_scope() {
        for (decode, message) in [
            ((|| panic!("bad\nheader")) as fn() -> anyhow::Result<()>, "bad\\nheader"),
            (|| std::panic::panic_any(String::from("owned")), "owned"),
            (|| std::panic::panic_any(42u32), "non-string panic payload"),
        ] {
            let error = guard(Path::new("bad.tif"), decode).unwrap_err();
            assert_eq!(error.downcast_ref::<DecoderPanic>().unwrap().0, message);
            assert!(!GUARDED.get());
        }
        guard(Path::new("outer"), || {
            assert!(guard::<()>(Path::new("inner"), || panic!("inner")).is_err());
            assert!(GUARDED.get());
            assert!(!std::thread::spawn(|| GUARDED.get()).join().unwrap());
            Ok(())
        })
        .unwrap();
        assert!(!GUARDED.get());
    }

    #[test]
    fn hook_only_suppresses_guarded_panics() {
        const CHILD: &str = "ROSIER_DECODER_HOOK_TEST";
        if std::env::var_os(CHILD).is_some() {
            let _ = env_logger::try_init();
            let _ = guard::<()>(Path::new("bad\nfile.tif"), || panic!("caught\nmessage"));
            let _ = std::thread::spawn(|| panic!("unrelated panic")).join();
            let _ = catch_unwind(|| panic!("after guard"));
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "decoder::tests::hook_only_suppresses_guarded_panics", "--nocapture"])
            .env(CHILD, "1")
            .env("RUST_LOG", "error")
            .env("RUST_BACKTRACE", "0")
            .output()
            .unwrap();
        assert!(output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(stderr.lines().filter(|l| l.contains("decoder panic")).count(), 1, "{stderr}");
        assert!(stderr.contains("bad\\nfile.tif") && stderr.contains("caught\\nmessage"), "{stderr}");
        assert_eq!(stderr.matches("panicked at").count(), 2, "{stderr}");
        assert!(stderr.contains("unrelated panic") && stderr.contains("after guard"));
    }
}
