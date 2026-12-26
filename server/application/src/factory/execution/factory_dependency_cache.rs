//! Shares complete verified dependency sets within one server runtime.

use std::{
  collections::{BTreeMap, VecDeque},
  future::Future,
  sync::{Arc, Weak},
};

use futures_util::lock::Mutex;
use octacity_server_domain::PipelineNodeId;
use octacity_server_factory::FactoryDigest;
use octacity_server_store::{FactoryDependencyCacheScope, FactoryExecutionInputStore, StoreError};

use super::factory_dependency_preparation::VerifiedDependency;

const MAX_RETAINED_SETS: usize = 64;
// Keep at most one maximum-sized preparation, or several smaller sets.
const MAX_RETAINED_BYTES: usize = octacity_artifact_store::MAX_ARTIFACT_READ_BYTES as usize;

pub(super) type VerifiedDependencies = BTreeMap<PipelineNodeId, Vec<VerifiedDependency>>;
type Slot = Mutex<Option<Arc<VerifiedDependencies>>>;

/// Bounded, process-local cache shared by the trusted Command and Codex
/// preparers. Durable Build publications own all retained execution inputs.
#[derive(Clone, Default)]
pub struct FactoryPreparedDependencyCache {
  state: Arc<Mutex<CacheState>>,
  maintenance: Option<Arc<dyn Fn(FactoryDependencyCacheMaintenance) + Send + Sync>>,
}

/// Best-effort maintenance excluded from the Build preparation deadline.
pub enum FactoryDependencyCacheMaintenance {
  /// Remove a lease only if the failed fetch still owns it.
  Release {
    /// Exact Project and preparation key.
    scope: FactoryDependencyCacheScope,
    /// Owner token captured when acquiring the lease.
    owner: uuid::Uuid,
  },
  /// Drop a rejected reuse hint without touching the publication or its Run.
  Forget {
    /// Exact Project and preparation key.
    scope: FactoryDependencyCacheScope,
    /// Publication whose verified inputs were unavailable or invalid.
    operation: FactoryDigest,
  },
}

impl FactoryDependencyCacheMaintenance {
  /// Apply a queued operation using the authoritative store's ownership checks.
  pub async fn apply(self, store: &impl FactoryExecutionInputStore) -> Result<(), StoreError> {
    match self {
      Self::Release { scope, owner } => store.release_factory_dependency_fetch(scope, owner).await,
      Self::Forget { scope, operation } => store.forget_factory_dependency_cache_candidate(scope, operation).await,
    }
  }
}

#[derive(Default)]
struct CacheState {
  slots: BTreeMap<FactoryDigest, Weak<Slot>>,
  retained: VecDeque<(Arc<Slot>, usize)>,
  retained_bytes: usize,
}

impl FactoryPreparedDependencyCache {
  /// Installs a nonblocking, bounded maintenance dispatcher in the host.
  pub fn with_maintenance(
    mut self,
    enqueue: impl Fn(FactoryDependencyCacheMaintenance) + Send + Sync + 'static,
  ) -> Self {
    self.maintenance = Some(Arc::new(enqueue));
    self
  }

  pub(super) fn schedule(&self, work: FactoryDependencyCacheMaintenance) {
    if let Some(enqueue) = &self.maintenance {
      enqueue(work);
    }
  }

  pub(super) async fn prepare<E>(
    &self,
    key: FactoryDigest,
    prepare: impl Future<Output = Result<VerifiedDependencies, E>>,
  ) -> Result<Arc<VerifiedDependencies>, E> {
    let slot = {
      let mut state = self.state.lock().await;
      state.slots.retain(|_, slot| slot.strong_count() > 0);
      let entry = state.slots.entry(key).or_default();
      match entry.upgrade() {
        Some(slot) => slot,
        None => {
          let slot = Arc::new(Slot::default());
          *entry = Arc::downgrade(&slot);
          slot
        }
      }
    };
    let mut entry = slot.lock().await;
    if let Some(verified) = entry.as_ref() {
      return Ok(verified.clone());
    }
    // Only the lock for this key is held during I/O. An error or cancellation
    // leaves the slot empty so a waiter may prepare under its own deadline.
    let verified = Arc::new(prepare.await?);
    let bytes = verified.values().flatten().map(|file| file.bytes.len()).sum();
    self.state.lock().await.retain(slot.clone(), bytes);
    *entry = Some(verified.clone());
    Ok(verified)
  }
}

impl CacheState {
  fn retain(&mut self, slot: Arc<Slot>, bytes: usize) {
    if bytes > MAX_RETAINED_BYTES {
      return;
    }
    while self.retained.len() >= MAX_RETAINED_SETS || self.retained_bytes + bytes > MAX_RETAINED_BYTES {
      let Some((_, evicted_bytes)) = self.retained.pop_front() else {
        break;
      };
      self.retained_bytes -= evicted_bytes;
    }
    self.retained.push_back((slot, bytes));
    self.retained_bytes += bytes;
  }
}
