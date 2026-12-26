//! Shared private-input cleanup pagination and rechecks in the PostgreSQL adapter.

use octacity_server_domain::{EntityKind, Timestamp};
use octacity_server_store::{FactoryInputCleanupCursor, StoreError, StoreInputError, StoreOperation};

const PRIVATE_INPUT_CLEANUP_RECHECK_MILLIS: i64 = 3_600_000;

pub(crate) fn private_input_recheck_at(deleted_at: Timestamp) -> Option<Timestamp> {
  let millis = deleted_at
    .unix_millis()
    .checked_add(PRIVATE_INPUT_CLEANUP_RECHECK_MILLIS)?;
  Timestamp::from_unix_millis(millis).ok()
}

pub(crate) fn validate_cleanup_limit(limit: u16) -> Result<(), StoreError> {
  if !(1..=octacity_server_store::MAX_ARTIFACT_PAGE_SIZE).contains(&limit) {
    return Err(StoreError::InvalidInput {
      operation: StoreOperation::RetainFactoryExecutionInputs,
      source: StoreInputError::InvalidFactoryBuild,
    });
  }
  Ok(())
}

/// One indexed window before inspecting or locking cleanup owners.
pub(crate) struct CleanupSweep<'a> {
  pub(crate) scan_limit: u16,
  pub(crate) cutoff: Timestamp,
  pub(crate) after: (i64, &'a [u8]),
  scan_through: Timestamp,
}

impl<'a> CleanupSweep<'a> {
  pub(crate) fn new(now: Timestamp, limit: u16, cursor: Option<&'a FactoryInputCleanupCursor>) -> Self {
    let scan_through = cursor.map_or(now, |cursor| cursor.scan_through);
    Self {
      // Allow one extra page's worth of owners to absorb contention.
      scan_limit: limit * 2,
      cutoff: scan_through.min(now),
      after: cursor.map_or((i64::MIN, &[]), |cursor| {
        (cursor.due_at_millis, cursor.operation_id.as_slice())
      }),
      scan_through,
    }
  }

  pub(crate) fn cursor(&self, due_at_millis: i64, operation_id: Vec<u8>) -> FactoryInputCleanupCursor {
    FactoryInputCleanupCursor {
      scan_through: self.scan_through,
      due_at_millis,
      operation_id,
    }
  }

  /// Resume after the last owner that filled the delete batch, or after the
  /// scanned page if the worker had spare capacity including skipped locks.
  pub(crate) fn resume_after<T>(&self, page: Vec<T>, last_selected: Option<i64>) -> Result<Option<T>, StoreError> {
    let visited = last_selected
      .map(|ordinality| usize::try_from(ordinality).map_err(|_| conflict()))
      .transpose()?
      .unwrap_or(page.len());
    if visited == page.len() && page.len() < usize::from(self.scan_limit) {
      return Ok(None);
    }
    let last = visited.checked_sub(1).ok_or_else(conflict)?;
    page.into_iter().nth(last).map(Some).ok_or_else(conflict)
  }
}

fn conflict() -> StoreError {
  StoreError::Conflict {
    entity: EntityKind::Artifact,
  }
}
