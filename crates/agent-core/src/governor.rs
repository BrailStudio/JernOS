use std::sync::Arc;

use serde::Serialize;
use sysinfo::System;
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::error::{AgentError, Result};

/// Kinds of heavy work. Only one may run at a time (important on 4 GB machines).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heavy {
    Llm,
    Speech,
    Browser,
}

impl Heavy {
    /// Minimum free RAM (MB) required before starting this kind of work.
    pub fn min_free_mb(self) -> u64 {
        match self {
            Heavy::Llm => 1100,
            Heavy::Speech => 350,
            Heavy::Browser => 800,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MemStatus {
    pub total_mb: u64,
    pub free_mb: u64,
    pub used_pct: u8,
}

/// The resource governor: one heavy slot, plus a free-RAM check.
#[derive(Clone)]
pub struct Governor {
    slot: Arc<Mutex<()>>,
}

impl Default for Governor {
    fn default() -> Self {
        Self::new()
    }
}

impl Governor {
    pub fn new() -> Self {
        Self { slot: Arc::new(Mutex::new(())) }
    }

    pub fn status() -> MemStatus {
        let mut sys = System::new();
        sys.refresh_memory();
        let total = sys.total_memory() / 1_048_576;
        let free = sys.available_memory() / 1_048_576;
        let used_pct = if total == 0 {
            0
        } else {
            ((total.saturating_sub(free) * 100) / total).min(100) as u8
        };
        MemStatus { total_mb: total, free_mb: free, used_pct }
    }

    /// Take the heavy slot only if it is free right now (used for wake word checks, which are
    /// simply skipped while the assistant is busy).
    pub fn try_acquire(&self, kind: Heavy) -> Result<OwnedMutexGuard<()>> {
        let guard = self
            .slot
            .clone()
            .try_lock_owned()
            .map_err(|_| AgentError::Tool("busy".into()))?;
        let have = Self::status().free_mb;
        let need = kind.min_free_mb();
        if have < need {
            return Err(AgentError::LowMemory { need_mb: need, have_mb: have });
        }
        Ok(guard)
    }

    /// Wait for the heavy slot. When `enforce` is false the RAM check is skipped
    /// (use this when the model is already resident in memory).
    pub async fn acquire(&self, kind: Heavy, enforce: bool) -> Result<OwnedMutexGuard<()>> {
        let guard = self.slot.clone().lock_owned().await;
        if enforce {
            let have = Self::status().free_mb;
            let need = kind.min_free_mb();
            if have < need {
                return Err(AgentError::LowMemory { need_mb: need, have_mb: have });
            }
        }
        Ok(guard)
    }
}
