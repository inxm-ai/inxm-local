//! Abort signals for runs the local MCP server executes.
//!
//! MCP runs execute detached from the request that started them, inside the
//! same process as the desktop engine. One registry instance is shared by the
//! MCP server (which registers each run once its id is known) and the desktop
//! engine, so both the MCP `abort_run` tool and the desktop Abort button can
//! stop a long or hung MCP step instead of waiting for it (issue #42).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::oneshot;

/// Cancel signal per run id. `None` marks a run whose abort was already
/// requested and is still stopping.
type Signals = HashMap<String, Option<oneshot::Sender<()>>>;

#[derive(Clone, Default)]
pub struct RunAborts {
    signals: Arc<Mutex<Signals>>,
}

impl RunAborts {
    /// Make `run_id` abortable through [`RunAborts::signal`].
    pub(crate) fn register(&self, run_id: &str, cancel: oneshot::Sender<()>) {
        self.lock().insert(run_id.to_owned(), Some(cancel));
    }

    /// Forget `run_id` once its execution has ended, however it ended.
    pub(crate) fn forget(&self, run_id: &str) {
        self.lock().remove(run_id);
    }

    /// Ask the run to stop. Returns `true` when the run executes here and is
    /// now (or was already) stopping, and `false` when it is not registered
    /// or its execution ended before the signal could be delivered.
    pub(crate) fn signal(&self, run_id: &str) -> bool {
        let cancel = self.lock().get_mut(run_id).map(Option::take);
        match cancel {
            Some(Some(cancel)) => cancel.send(()).is_ok(),
            Some(None) => true,
            None => false,
        }
    }

    #[cfg(test)]
    pub(crate) fn registered(&self) -> Vec<String> {
        self.lock().keys().cloned().collect()
    }

    /// Recover a poisoned lock: a panicking holder cannot leave the map
    /// structurally unsound, and abort bookkeeping is not worth failing over.
    fn lock(&self) -> std::sync::MutexGuard<'_, Signals> {
        self.signals
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_reaches_a_registered_run_once_and_reports_repeats() {
        let aborts = RunAborts::default();
        let (cancel, mut cancel_rx) = oneshot::channel();
        aborts.register("run", cancel);

        assert!(aborts.signal("run"));
        assert!(cancel_rx.try_recv().is_ok());
        assert!(
            aborts.signal("run"),
            "a repeated abort is still in progress"
        );

        aborts.forget("run");
        assert!(!aborts.signal("run"));
    }

    #[test]
    fn signal_reports_a_run_whose_execution_already_ended() {
        let aborts = RunAborts::default();
        let (cancel, cancel_rx) = oneshot::channel();
        aborts.register("run", cancel);
        drop(cancel_rx);

        assert!(!aborts.signal("run"));
    }
}
