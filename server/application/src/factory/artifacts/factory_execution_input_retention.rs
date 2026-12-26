//! Bounded cleanup of durable private compiler and Project inputs.
use crate::ApplicationError;
use octacity_artifact_store::{ArtifactObject, ArtifactStore};
use octacity_server_domain::Timestamp;
use octacity_server_store::{
  CompleteFactoryExecutionInputDeletion, FactoryExecutionInputDeletion, FactoryExecutionInputDeletionCompletion,
  FactoryExecutionInputRetentionScope, FactoryExecutionInputRetentionStore, FactoryInputCleanupCursor,
  PublishedExecutionInput,
};
use std::sync::Arc;

/// Deletes expired immutable objects before acknowledging their cleanup.
/// Failures leave the exact identity available for another bounded pass.
pub struct FactoryExecutionInputRetentionWorker<S, B: ?Sized> {
  store: Arc<S>,
  bytes: Arc<B>,
  compiler_cursor: futures_util::lock::Mutex<Option<FactoryInputCleanupCursor>>,
  project_text_cursor: futures_util::lock::Mutex<Option<FactoryInputCleanupCursor>>,
  project_skill_cursor: futures_util::lock::Mutex<Option<FactoryInputCleanupCursor>>,
}
impl<S: FactoryExecutionInputRetentionStore, B: ArtifactStore + ?Sized> FactoryExecutionInputRetentionWorker<S, B> {
  /// Installs authoritative expiration and idempotent physical deletion.
  pub fn new(store: Arc<S>, bytes: Arc<B>) -> Self {
    Self {
      store,
      bytes,
      compiler_cursor: Default::default(),
      project_text_cursor: Default::default(),
      project_skill_cursor: Default::default(),
    }
  }

  /// Runs one bounded pass per scope, allowing all three to finish before reporting an error.
  pub async fn run_once(
    &self,
    observed_at: Timestamp,
    retry_at: Timestamp,
    limit: u16,
  ) -> Result<usize, ApplicationError> {
    use FactoryExecutionInputRetentionScope::{Compiler, ProjectSkill, ProjectText};
    let (compiler, text, skill) = futures_util::join!(
      self.run_scope_once(observed_at, retry_at, limit, Compiler),
      self.run_scope_once(observed_at, retry_at, limit, ProjectText),
      self.run_scope_once(observed_at, retry_at, limit, ProjectSkill),
    );
    Ok(compiler? + text? + skill?)
  }

  /// Removes at most `limit` objects from one scope, rescheduling individual failures.
  /// Replica overlap is safe: expired identities cannot be republished, and
  /// both physical deletion and durable acknowledgements are idempotent.
  pub async fn run_scope_once(
    &self,
    observed_at: Timestamp,
    retry_at: Timestamp,
    limit: u16,
    scope: FactoryExecutionInputRetentionScope,
  ) -> Result<usize, ApplicationError> {
    let inputs = {
      let cursor = match scope {
        FactoryExecutionInputRetentionScope::Compiler => &self.compiler_cursor,
        FactoryExecutionInputRetentionScope::ProjectText => &self.project_text_cursor,
        FactoryExecutionInputRetentionScope::ProjectSkill => &self.project_skill_cursor,
      };
      let mut cursor = cursor.lock().await;
      let page = self
        .store
        .expired_execution_inputs_page(observed_at, limit, scope, cursor.as_ref())
        .await?;
      *cursor = page.next;
      page.inputs
    };
    let mut completed = 0;
    let mut first_failure = None;
    let mut retry = Vec::new();
    for input in inputs {
      match self.delete(&input, observed_at, scope).await {
        Ok(deleted) => completed += usize::from(deleted),
        Err(error) => {
          first_failure.get_or_insert(error);
          retry.push(input);
        }
      }
    }
    for input in retry {
      // A failure to reschedule leaves the original candidate due.
      let _ = self
        .store
        .defer_execution_input_deletion(&input, observed_at, retry_at, scope)
        .await;
    }
    first_failure.map_or(Ok(completed), Err)
  }

  async fn delete(
    &self,
    input: &PublishedExecutionInput,
    observed_at: Timestamp,
    scope: FactoryExecutionInputRetentionScope,
  ) -> Result<bool, ApplicationError> {
    let Some(deletion) = self
      .store
      .begin_factory_execution_input_deletion(input, observed_at, scope)
      .await?
    else {
      return Ok(false);
    };
    let object = ArtifactObject::new(
      input.artifact_id,
      input.upload_id,
      input.size_bytes,
      input.digest.to_string(),
      input.media_type.as_str(),
    )
    .map_err(|_| ApplicationError::invalid())?;
    match deletion {
      FactoryExecutionInputDeletion::RetireCompilerInput => self.bytes.retire_compiler_input(&object).await,
      FactoryExecutionInputDeletion::DeleteProjectInput => self.bytes.delete(&object).await,
    }
    .map_err(|_| ApplicationError::unavailable())?;
    let completion = self
      .store
      .complete_factory_execution_input_deletion(
        CompleteFactoryExecutionInputDeletion {
          expected: input.clone(),
          deleted_at: observed_at,
        },
        scope,
      )
      .await?;
    Ok(completion == FactoryExecutionInputDeletionCompletion::Acknowledged)
  }
}
