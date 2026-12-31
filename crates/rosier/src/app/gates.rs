//! Where the tests hold a background read back before its result is taken in, and
//! count those taken in. The app itself has nothing of it.

use super::Base;

/// How many reads of each kind waited at a gate that was closed, and how many went on.
#[cfg(test)]
pub(crate) type GateLog = std::sync::Arc<std::sync::Mutex<std::collections::HashMap<&'static str, (usize, usize)>>>;

/// A place to wait at in a test. In the app it is always open.
pub(crate) struct Gate {
    #[cfg(test)]
    until: Option<async_channel::Receiver<()>>,
    #[cfg(test)]
    name: &'static str,
    #[cfg(test)]
    log: GateLog,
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

#[cfg_attr(not(test), expect(clippy::unused_self, reason = "the tests look a gate up in it"))]
impl Base {
    /// The gate a test closed for the next read of the kind `name`, or else for every such read.
    pub(crate) fn gate(&mut self, name: &'static str) -> Gate {
        #[cfg(not(test))]
        let _ = name;
        Gate {
            #[cfg(test)]
            until: self.closed_gate(name),
            #[cfg(test)]
            name,
            #[cfg(test)]
            log: self.test_gate_log.clone(),
        }
    }

    #[cfg(test)]
    fn closed_gate(&mut self, name: &'static str) -> Option<async_channel::Receiver<()>> {
        let every = format!("every {name}");
        self.test_gates.remove(name).or_else(|| self.test_gates.get(every.as_str()).cloned())
    }
}
