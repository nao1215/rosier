//! What the tests count in the app, and where they hold a background read back
//! before its result is taken in. Outside the tests nothing is counted and every
//! gate is open, so the app itself keeps nothing of it.

/// What the tests count. The last one says how many there are (see `Probe::counts`).
#[derive(Clone, Copy)]
pub(crate) enum Count {
    /// The grid's files were listed.
    Recomputed,
    /// A picture was asked to be read for a pane.
    Loads,
    /// Pages of a column were asked for.
    StripRequests,
    /// A picture of a place in a video was asked for.
    SeekRequests,
    /// A player was started for a pane to play a video in.
    VideoOpens,
    /// Files given to rosier were found in the library, to open.
    GivenFound,
    /// A column of pages looked for the pages it wants.
    ColumnFills,
}

/// Counts one more of `what` in a test.
pub(crate) fn count(what: Count) {
    #[cfg(test)]
    PROBE.with_borrow_mut(|p| p.counts[what as usize] += 1);
    #[cfg(not(test))]
    let _ = what;
}

/// Whether a test makes rescans wait, to see what happens before the library notices.
#[cfg(not(test))]
pub(crate) fn holds_rescans() -> bool {
    false
}

/// Whether a test lets columns glide only when it moves them. gpui draws again at
/// once in tests, so a slideshow would glide to the end of its column in one step.
#[cfg(not(test))]
pub(crate) fn holds_glides() -> bool {
    false
}

/// A place for a read to wait at in a test. In the app it is always open.
#[cfg(not(test))]
pub(crate) struct Gate;

/// A place for a read to wait at in a test.
#[cfg(test)]
pub(crate) struct Gate {
    until: Option<async_channel::Receiver<()>>,
    name: &'static str,
    log: GateLog,
}

/// The gate a test closed for the next read of the kind `name`, or else for every such read.
pub(crate) fn gate(name: &'static str) -> Gate {
    #[cfg(test)]
    {
        PROBE.with_borrow_mut(|p| Gate { until: p.closed_gate(name), name, log: p.log.clone() })
    }
    #[cfg(not(test))]
    {
        let _ = name;
        Gate
    }
}

impl Gate {
    pub(crate) async fn pass(self) {
        #[cfg(test)]
        self.told().await;
    }

    /// Waits until the test opens the gate. Returns whether it did so with a message.
    #[cfg(test)]
    async fn told(self) -> bool {
        let count = |went: bool| {
            let mut log = self.log.lock().unwrap();
            let counts = log.entry(self.name).or_default();
            *if went { &mut counts.1 } else { &mut counts.0 } += 1;
        };
        let mut told = false;
        if let Some(until) = &self.until {
            count(false);
            told = until.recv().await.is_ok();
        }
        count(true);
        told
    }

    /// Does `work` and holds what it gives back at the gate.
    pub(crate) async fn hold<T>(self, work: impl Future<Output = T>) -> T {
        let done = work.await;
        self.pass().await;
        done
    }

    /// The same for work that may fail. A message through the gate makes it fail.
    pub(crate) async fn try_hold<T>(self, work: impl Future<Output = anyhow::Result<T>>) -> anyhow::Result<T> {
        let done = work.await;
        #[cfg(test)]
        anyhow::ensure!(!self.told().await, "failed for the test");
        done
    }
}

#[cfg(test)]
pub(crate) use tests::*;

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use async_channel::Receiver;

    use super::Count;

    /// How many reads of each kind waited at a gate that was closed, and how many went on.
    pub(crate) type GateLog = Arc<Mutex<HashMap<&'static str, (usize, usize)>>>;

    /// What a test set and counted for the rosier it opened last.
    #[derive(Default)]
    pub(super) struct Probe {
        pub(super) counts: [usize; Count::ColumnFills as usize + 1],
        gates: HashMap<&'static str, Receiver<()>>,
        /// The gates that the next rosier a test opens starts with.
        at_start: HashMap<&'static str, Receiver<()>>,
        pub(super) log: GateLog,
        hold_rescans: bool,
        hold_glides: bool,
    }

    impl Probe {
        pub(super) fn closed_gate(&mut self, name: &'static str) -> Option<Receiver<()>> {
            let every = format!("every {name}");
            self.gates.remove(name).or_else(|| self.gates.get(every.as_str()).cloned())
        }
    }

    thread_local! {
        pub(super) static PROBE: std::cell::RefCell<Probe> = std::cell::RefCell::default();
    }

    /// Starts again for a new rosier. It keeps only the gates set for its start.
    /// A gate already made for the rosier before still counts in the log of that one.
    pub(crate) fn start() {
        PROBE.with_borrow_mut(|p| {
            let gates = std::mem::take(&mut p.at_start);
            *p = Probe { gates, ..Probe::default() };
        });
    }

    /// How many of `what` were counted since the rosier started.
    pub(crate) fn counted(what: Count) -> usize {
        PROBE.with_borrow(|p| p.counts[what as usize])
    }

    /// Closes the gate `name` until a message comes through `until` or it is dropped.
    /// A name that starts with "every " closes it for every read of that kind.
    pub(crate) fn close_gate(name: &'static str, until: Receiver<()>) {
        PROBE.with_borrow_mut(|p| drop(p.gates.insert(name, until)));
    }

    /// Closes the gate `name` for the next rosier a test opens.
    pub(crate) fn close_gate_at_start(name: &'static str, until: Receiver<()>) {
        PROBE.with_borrow_mut(|p| drop(p.at_start.insert(name, until)));
    }

    /// Opens every gate no read has come to yet. Only the change tables use it, which run on
    /// Linux.
    #[cfg(target_os = "linux")]
    pub(crate) fn open_gates() {
        PROBE.with_borrow_mut(|p| p.gates.clear());
    }

    /// Whether the gate `name` is still closed, with no read at it yet.
    pub(crate) fn is_closed(name: &str) -> bool {
        PROBE.with_borrow(|p| p.gates.contains_key(name))
    }

    /// How many reads of the kind `name` waited at their gate, and how many went on.
    pub(crate) fn at_gate(name: &str) -> (usize, usize) {
        gate_log().lock().unwrap().get(name).copied().unwrap_or_default()
    }

    pub(crate) fn gate_log() -> GateLog {
        PROBE.with_borrow(|p| p.log.clone())
    }

    pub(crate) fn hold_rescans(on: bool) {
        PROBE.with_borrow_mut(|p| p.hold_rescans = on);
    }

    pub(crate) fn hold_glides(on: bool) {
        PROBE.with_borrow_mut(|p| p.hold_glides = on);
    }

    /// Whether a test makes rescans wait, to see what happens before the library notices.
    pub(crate) fn holds_rescans() -> bool {
        PROBE.with_borrow(|p| p.hold_rescans)
    }

    /// Whether a test lets columns glide only when it moves them. gpui draws again at
    /// once in tests, so a slideshow would glide to the end of its column in one step.
    pub(crate) fn holds_glides() -> bool {
        PROBE.with_borrow(|p| p.hold_glides)
    }
}
