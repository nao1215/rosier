//! Where the tests hold a background read back before its result is taken in, and
//! count those taken in. The app itself has nothing of it.

use super::Rosier;

/// A place to wait at in a test. In the app it is always open.
pub(crate) struct Gate {
    #[cfg(test)]
    until: Option<async_channel::Receiver<()>>,
}

#[cfg(test)]
thread_local! {
    /// The gates that the next rosier a test opens starts with.
    pub(crate) static AT_START: std::cell::RefCell<std::collections::HashMap<&'static str, async_channel::Receiver<()>>> =
        std::cell::RefCell::default();
}

impl Gate {
    pub(crate) async fn pass(self) {
        #[cfg(test)]
        if let Some(until) = self.until {
            let _ = until.recv().await;
        }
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
            until: (self.test_gates.remove(name))
                .or_else(|| self.test_gates.get(format!("every {name}").as_str()).cloned()),
        }
    }

    /// The gate a test closed for every read of the kind `name`.
    pub(crate) fn gate(&self, name: &'static str) -> Gate {
        #[cfg(not(test))]
        let _ = name;
        Gate {
            #[cfg(test)]
            until: self.test_gates.get(name).cloned(),
        }
    }

    /// Counts a read of the kind `name` that came in.
    pub(crate) fn came_in(&mut self, name: &'static str) {
        #[cfg(not(test))]
        let _ = name;
        #[cfg(test)]
        {
            *self.test_decode_completed.entry(name).or_default() += 1;
        }
    }
}
