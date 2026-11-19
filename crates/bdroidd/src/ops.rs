// SPDX-License-Identifier: GPL-3.0-or-later
//! Long operations: start on a worker, publish progress, finish with `op.done`.

use bdroid_proto::{ErrorKind, Event, RpcError};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::server::Server;

/// Encode a typed result for `op.done` without leaking a serde failure as a panic.
pub(crate) fn value<T: serde::Serialize>(value: T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))
}

/// What a worker uses to report progress and observe `op.cancel`.
pub(crate) struct OperationContext {
    server: Server,
    id: String,
    cancel: Arc<AtomicBool>,
}

impl OperationContext {
    pub(crate) fn new(server: Server, id: String, cancel: Arc<AtomicBool>) -> Self {
        Self { server, id, cancel }
    }

    pub(crate) fn cancel_flag(&self) -> &AtomicBool {
        &self.cancel
    }

    pub(crate) fn progress(&self, phase: &str, done: u64, total: u64) {
        self.server.publish(Event::OpProgress {
            op_id: self.id.clone(),
            phase: phase.to_owned(),
            done,
            total,
        });
    }
}

impl Server {
    /// Run `work` on a worker thread and return its id immediately. The client must
    /// subscribe before calling the start method: events are not replayed.
    pub(crate) fn start_operation<F>(&self, work: F) -> String
    where
        F: FnOnce(OperationContext) -> Result<Value, RpcError> + Send + 'static,
    {
        let id = format!("op-{}", self.next_op.fetch_add(1, Ordering::Relaxed));
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut ops) = self.ops.lock() {
            ops.insert(id.clone(), Arc::clone(&cancel));
        }
        let server = self.clone();
        let worker_id = id.clone();
        std::thread::spawn(move || {
            let context = OperationContext::new(server.clone(), worker_id.clone(), cancel);
            let result = work(context);
            server.finish_operation(&worker_id, result);
        });
        id
    }

    fn finish_operation(&self, id: &str, result: Result<Value, RpcError>) {
        if let Ok(mut ops) = self.ops.lock() {
            ops.remove(id);
        }
        let (result, error) = match result {
            Ok(value) => (Some(value), None),
            Err(error) => (None, Some(error)),
        };
        self.publish(Event::OpDone {
            op_id: id.to_owned(),
            result,
            error,
        });
    }

    /// Set the cooperative cancel flag. `false` means the operation already finished.
    pub(crate) fn cancel_operation(&self, id: &str) -> bool {
        let Ok(ops) = self.ops.lock() else {
            return false;
        };
        match ops.get(id) {
            Some(cancel) => {
                cancel.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::server;
    use bdroid_proto::{ErrorKind, Event};

    #[test]
    fn a_worker_publishes_done_with_its_result() {
        let (server, _dir) = server();
        let (events, _lagged, _id) = server.subscribe();
        let op = server.start_operation(|_| Ok(serde_json::json!({"ok": true})));
        let event = events
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        assert_eq!(
            event,
            Event::OpDone {
                op_id: op,
                result: Some(serde_json::json!({"ok": true})),
                error: None,
            }
        );
    }

    #[test]
    fn cancel_reaches_a_running_worker_and_a_missing_id_is_false() {
        let (server, _dir) = server();
        let op = server.start_operation(|context| {
            while !context.cancel_flag().load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(RpcError::new(ErrorKind::Cancelled, "cancelled"))
        });
        assert!(server.cancel_operation(&op));
        assert!(!server.cancel_operation("op-missing"));
    }
}
