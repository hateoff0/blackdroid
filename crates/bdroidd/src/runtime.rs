// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime listing, per-instance binding and rollback.

use bdroid_proto::{ErrorKind, RpcError, RuntimeBindingResult, RuntimeList};

use crate::server::Server;

impl Server {
    pub(crate) fn use_runtime(
        &self,
        name: &str,
        runtime_id: &str,
    ) -> Result<RuntimeBindingResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .use_runtime(name, runtime_id)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))
    }

    pub(crate) fn rollback_runtime(&self, name: &str) -> Result<RuntimeBindingResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .rollback_runtime(name)
            .map_err(|e| RpcError::new(ErrorKind::State, e.to_string()))
    }

    pub(crate) fn runtimes(&self) -> Result<RuntimeList, RpcError> {
        let mut client = self.rootd()?;
        client
            .list_runtimes()
            .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string()))
    }
}
