// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-user cap on concurrently running instances.
//!
//! The daemon is the shared path for the launcher and CLI; a direct rootd client can
//! still bypass this guardrail. A slot is reserved under a short mutex so two starts
//! cannot both pass the check; the lock is never held while a guest boots.

use bdroid_core::InstanceLimitMode;
use bdroid_proto::{ErrorKind, RpcError};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// `running` already excludes the target instance. Soft mode returns a warning
/// and allows the start; hard mode refuses it.
pub(crate) fn admit(
    mode: InstanceLimitMode,
    max: u32,
    running: usize,
) -> Result<Option<String>, RpcError> {
    if mode == InstanceLimitMode::Off || max == 0 || running < max as usize {
        return Ok(None);
    }
    let message = format!(
        "{running} instances are running; the limit is {max}. Stop one or raise the limit."
    );
    match mode {
        InstanceLimitMode::Soft => Ok(Some(message)),
        _ => Err(RpcError::new(ErrorKind::Precondition, message).with_hint(
            "stop an instance or run: bdroid config set user.max_running_instances <n>",
        )),
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Slots {
    reserved: Arc<Mutex<HashSet<String>>>,
}

#[derive(Debug)]
pub(crate) struct Slot {
    reserved: Arc<Mutex<HashSet<String>>>,
    name: String,
    warning: Option<String>,
}

impl Slot {
    pub(crate) fn warning(&self) -> Option<String> {
        self.warning.clone()
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Ok(mut reserved) = self.reserved.lock() {
            reserved.remove(&self.name);
        }
    }
}

impl Slots {
    /// Count live instances plus in-flight reservations and reserve one slot for
    /// `name`. A live or already-reserved target consumes no new slot.
    pub(crate) fn acquire(
        &self,
        name: &str,
        mode: InstanceLimitMode,
        max: u32,
        live: &[String],
    ) -> Result<Option<Slot>, RpcError> {
        if mode == InstanceLimitMode::Off || max == 0 || live.iter().any(|id| id == name) {
            return Ok(None);
        }
        let mut reserved = self
            .reserved
            .lock()
            .map_err(|_| RpcError::new(ErrorKind::Internal, "instance limit lock is poisoned"))?;
        if reserved.contains(name) {
            return Ok(None);
        }
        let running = live.iter().filter(|id| *id != name).count()
            + reserved.iter().filter(|id| *id != name).count();
        let warning = admit(mode, max, running)?;
        reserved.insert(name.to_owned());
        drop(reserved);
        Ok(Some(Slot {
            reserved: self.reserved.clone(),
            name: name.to_owned(),
            warning,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;
    use std::thread;

    fn live(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn below_the_limit_is_silent_and_off_or_zero_disables_the_check() {
        assert_eq!(admit(InstanceLimitMode::Hard, 2, 1).unwrap(), None);
        assert_eq!(admit(InstanceLimitMode::Soft, 2, 1).unwrap(), None);
        assert_eq!(admit(InstanceLimitMode::Hard, 0, 5).unwrap(), None);
        assert_eq!(admit(InstanceLimitMode::Off, 1, 5).unwrap(), None);
    }

    #[test]
    fn hard_refuses_at_the_limit_and_soft_warns() {
        let error = admit(InstanceLimitMode::Hard, 2, 2).unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::Precondition);
        assert!(error.message.contains("limit is 2"));
        assert!(error.hint.is_some());

        let warning = admit(InstanceLimitMode::Soft, 2, 2).unwrap().unwrap();
        assert!(warning.contains("limit is 2"));
    }

    #[test]
    fn a_running_target_consumes_no_new_slot() {
        let slots = Slots::default();
        assert!(
            slots
                .acquire("alpha", InstanceLimitMode::Hard, 1, &live(&["alpha"]))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn concurrent_starts_cannot_both_take_the_last_slot() {
        let slots = Arc::new(Slots::default());
        let barrier = Arc::new(Barrier::new(2));
        let mut handles = Vec::new();
        for name in ["alpha", "beta"] {
            let slots = slots.clone();
            let barrier = barrier.clone();
            handles.push(thread::spawn(move || {
                barrier.wait();
                slots.acquire(name, InstanceLimitMode::Hard, 1, &[])
            }));
        }
        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        let mut taken = Vec::new();
        let mut refused = 0;
        for result in results {
            match result {
                Ok(slot) => taken.push(slot),
                Err(_) => refused += 1,
            }
        }
        assert_eq!(taken.len(), 1);
        assert_eq!(refused, 1);
        assert!(taken[0].is_some());
        // The winner's guard is still alive; dropping it frees the slot.
        drop(taken);
        let next = slots.acquire("gamma", InstanceLimitMode::Hard, 1, &[]);
        assert!(next.unwrap().is_some(), "the released slot is reusable");
    }
}
