//! Where the tests hold a background read back before its result is taken in, and
//! count those taken in. The app itself has nothing of it.

use super::Rosier;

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
        if let Some(until) = self.until {
            self.log.lock().unwrap().entry(self.name).or_default().0 += 1;
            let _ = until.recv().await;
        }
        #[cfg(test)]
        {
            self.log.lock().unwrap().entry(self.name).or_default().1 += 1;
        }
    }

    /// Does `work` and holds what it gives back at the gate.
    pub(crate) async fn hold<T>(self, work: impl Future<Output = T>) -> T {
        let done = work.await;
        self.pass().await;
        done
    }
}

#[cfg_attr(not(test), allow(clippy::unused_self, reason = "the tests look a gate up in it"))]
impl Rosier {
    /// The gate a test closed for the next read of the kind `name`, or else for every such read.
    pub(crate) fn gate_once(&mut self, name: &'static str) -> Gate {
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

    /// The gate a test closed for every read of the kind `name`.
    pub(crate) fn gate(&self, name: &'static str) -> Gate {
        #[cfg(not(test))]
        let _ = name;
        Gate {
            #[cfg(test)]
            until: self.test_gates.get(name).cloned(),
            #[cfg(test)]
            name,
            #[cfg(test)]
            log: self.test_gate_log.clone(),
        }
    }
}
