//! The files of a solid 7z, decoded once and kept.
//!
//! A solid 7z packs its files as one stream, so a page can only be had by
//! decoding all before it. They are decoded on a thread of their own and each
//! can be read as soon as it is there. Read under the book's lock, the last
//! page of a 175 MB book kept its first one off the screen for the six seconds
//! the whole book takes.
//!
//! `window` has those of a book too large for that.

pub(crate) mod sevenz;
pub(crate) mod window;

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use anyhow::{Context as _, Result, bail};

#[derive(Default)]
struct State {
    got: HashMap<String, Vec<u8>>,
    /// Set once no more files come, with what went wrong if not all did.
    ended: Option<Option<String>>,
    /// Nobody reads the book any more.
    closed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn end(&self, error: Option<String>) {
        self.state().ended.get_or_insert(error);
        self.changed.notify_all();
    }
}

/// The decoded files, by their stored names. Dropped, it stops the decoding.
pub(crate) struct Solid {
    shared: Arc<Shared>,
    /// Whether the thread that decodes all of them was started.
    pub(crate) started: bool,
}

/// Where the decoder puts the files.
pub(crate) struct Sink(Arc<Shared>);

/// Waits for one file, without holding the book.
pub(crate) struct Wait(Arc<Shared>, String);

impl Solid {
    /// Keeps the files `got` by the first read, which are `all` of the book's,
    /// or some.
    pub(crate) fn new(got: HashMap<String, Vec<u8>>, all: bool) -> Self {
        let state = State { got, ended: all.then_some(None), closed: false };
        Self { shared: Arc::new(Shared { state: Mutex::new(state), changed: Condvar::new() }), started: all }
    }

    /// Runs `decode` on a thread. It gives every file to its sink.
    pub(crate) fn start(&mut self, decode: impl FnOnce(&Sink) -> Result<()> + Send + 'static) {
        self.started = true;
        let sink = Sink(self.shared.clone());
        let run = move || {
            // The readers get an error, not an endless wait, if it panics.
            let decode = std::panic::AssertUnwindSafe(|| decode(&sink));
            let done = crate::decoder::guard(std::path::Path::new("a solid 7z"), decode);
            sink.0.end(done.err().map(|e| format!("{e:#}")));
        };
        if let Err(e) = std::thread::Builder::new().name("solid 7z".into()).spawn(run) {
            self.shared.end(Some(e.to_string()));
        }
    }

    /// What to wait for before `name` can be taken. None when it is there, or
    /// never will be.
    pub(crate) fn wait_for(&self, name: &str) -> Option<Wait> {
        let state = self.shared.state();
        (state.ended.is_none() && !state.got.contains_key(name)).then(|| Wait(self.shared.clone(), name.to_owned()))
    }

    /// The bytes of `name`, waited for if they are still to come.
    pub(crate) fn take(&self, name: &str) -> Result<Vec<u8>> {
        if let Some(wait) = self.wait_for(name) {
            wait.wait();
        }
        let state = self.shared.state();
        if let Some(data) = state.got.get(name) {
            return Ok(data.clone());
        }
        match &state.ended {
            Some(Some(error)) => bail!("{name}: {error}"),
            _ => None.with_context(|| format!("{name} holds no data")),
        }
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.shared.state().got.contains_key(name)
    }

    /// How many files are decoded, and whether no more come.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn decoded(&self) -> (usize, bool) {
        let state = self.shared.state();
        (state.got.len(), state.ended.is_some())
    }
}

impl Drop for Solid {
    fn drop(&mut self) {
        self.shared.state().closed = true;
    }
}

impl Sink {
    /// Whether to decode the file `name`, which is not so for one decoded by
    /// the first read. Break when the book was closed.
    pub(crate) fn wants(&self, name: &str) -> ControlFlow<(), bool> {
        let state = self.0.state();
        if state.closed { ControlFlow::Break(()) } else { ControlFlow::Continue(!state.got.contains_key(name)) }
    }

    pub(crate) fn put(&self, name: String, data: Vec<u8>) {
        self.0.state().got.insert(name, data);
        self.0.changed.notify_all();
    }
}

impl Wait {
    pub(crate) fn wait(self) {
        let state = self.0.state();
        let waits = |s: &mut State| s.ended.is_none() && !s.got.contains_key(&self.1);
        drop(self.0.changed.wait_while(state, waits).unwrap_or_else(|e| e.into_inner()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn a_file_is_read_as_soon_as_it_is_there() {
        let (go, held) = channel::<()>();
        let mut s = Solid::new(HashMap::from([("0".to_owned(), vec![0])]), false);
        assert!(s.wait_for("1").is_some(), "still to come");
        s.start(move |sink| {
            for k in 0..3u8 {
                match sink.wants(&k.to_string()) {
                    ControlFlow::Break(()) => return Ok(()),
                    ControlFlow::Continue(wanted) => assert_eq!(wanted, k > 0, "not decoded twice"),
                }
                if k == 2 {
                    held.recv()?;
                }
                if k > 0 {
                    sink.put(k.to_string(), vec![k]);
                }
            }
            Ok(())
        });
        // The decoder is held before the last file: these must not wait.
        assert_eq!(s.take("0").unwrap(), [0]);
        assert_eq!(s.take("1").unwrap(), [1]);
        go.send(()).unwrap();
        assert_eq!(s.take("2").unwrap(), [2]);
        assert!(s.take("3").is_err(), "no such file, and no endless wait");
    }

    #[test]
    fn files_before_the_damage_are_kept_and_the_others_fail() {
        for panics in [false, true] {
            let mut s = Solid::new(HashMap::new(), false);
            s.start(move |sink| {
                sink.put("0".into(), vec![0]);
                assert!(!panics, "a decoder that panics");
                bail!("damaged")
            });
            assert_eq!(s.take("0").unwrap(), [0]);
            let error = s.take("1").unwrap_err().to_string();
            assert!(error.contains(if panics { "a decoder that panics" } else { "damaged" }), "{error}");
        }
    }

    #[test]
    fn closing_the_book_stops_the_decoding() {
        let (tell, told) = channel();
        let (go, held) = channel::<()>();
        let mut s = Solid::new(HashMap::new(), false);
        s.start(move |sink| {
            held.recv()?;
            tell.send(sink.wants("0").is_break())?;
            Ok(())
        });
        drop(s);
        go.send(()).unwrap();
        assert!(told.recv().unwrap());
    }
}
