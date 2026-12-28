//! Trusted deterministic validation over two explicitly selected immutable inputs.
use crate::factory::execution::factory_code_sources::{
  RepositoryCheck, combined_verification_classes, parse_project_checks, parse_repository_checks,
  requires_repository_targets, uses_project_check_plan, uses_repository_check_plan,
};
use crate::{ApplicationError, FactoryCandidateMaterialization, factory_node_candidate_materialization};
use octacity_protocol::{ChangeSetMaterializationV3, ProtectedInputManifestV3, ProtectedInputV3};
use octacity_server_artifacts::ArtifactRecord;
use octacity_server_domain::Timestamp;
use octacity_server_factory::{
  CandidateSubject, ChangeSet, ChangeSetId, DeterministicGateOutcome, FactoryArtifactReference, FactoryDigest,
  FactoryKey, FlowBuildIntent, FlowDataSchema, FlowNodeInput, FlowNodeKind, FlowNodeRecord, FlowResultRejection,
  MountMode, ProtectedTestBundle, ValidationFacts,
};
use serde::{Deserialize, Serialize};

/// Authoritative inputs selected by a trusted ordinary-Job compiler.
pub struct FactoryProtectedValidationRequest<'a> {
  /// Exact trusted-capture proof required whenever the pinned profile declares deliverables.
  /// Absence is valid only for profiles without a public-deliverable contract.
  pub deliverables: Option<&'a crate::VerifiedFactoryCandidateDeliverables>,
  /// Frozen command execution, including its exact selected Context.
  pub intent: &'a FlowBuildIntent,
  /// Previously verified implementation candidate.
  pub candidate: &'a ChangeSet,
  /// Published candidate Git bundle record.
  pub candidate_bundle: &'a ArtifactRecord,
  /// Published candidate capture-manifest record.
  pub candidate_manifest: &'a ArtifactRecord,
  /// Previously verified protected test bundle.
  pub tests: &'a ProtectedTestBundle,
  /// Published private test inventory record.
  pub test_manifest: &'a ArtifactRecord,
  /// Exact protected source records, read from the Artifact store.
  pub test_files: &'a [ArtifactRecord],
  /// Trusted current time used to enforce original retention.
  pub observed_at: Timestamp,
}
/// Validated signed-ready materialization; private fields prevent input replacement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryProtectedValidationMaterialization {
  input: FlowNodeInput,
  candidate: ChangeSet,
  capture: FactoryCandidateMaterialization,
  tests: ProtectedTestBundle,
  tests_retained_until: Option<Timestamp>,
  historical_tests: bool,
  inputs: Vec<ProtectedInputV3>,
  deliverable_contract: Option<FactoryDigest>,
  repository_checks: Vec<RepositoryCheck>,
}

#[cfg(test)]
#[test]
fn restored_verifier_proof_keeps_the_historical_cause_if_tests_expire_before_output_qualification() {
  use super::tests::factory_protected_validation_input_source_tests::retained_validation_fixture;
  use octacity_server_factory::FlowPreparationFailure;
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = retained_validation_fixture(false, 4, |_, _, _| {}).await;
    let mut proof = fixture.materialized;
    let expiry = proof.tests_retained_until.unwrap();
    assert_eq!(
      proof.verify_retention_at(expiry).unwrap_err().classification(),
      crate::ApplicationFailure::Invalid,
    );
    proof.historical_tests = true;
    let before = Timestamp::from_unix_millis(expiry.unix_millis() - 1).unwrap();
    assert!(proof.verify_retention_at(before).is_ok());
    assert!(matches!(
      proof.verify_retention_at(expiry),
      Err(ApplicationError::FactoryPreparationRejected(
        FlowPreparationFailure::PrReworkVerificationUnavailable
      ))
    ));
  });
}
fn repository_checks(input: &FlowNodeInput) -> Result<Vec<RepositoryCheck>, ApplicationError> {
  let schema = input.payload().schema();
  if !uses_repository_check_plan(schema) {
    return Ok(Vec::new());
  }
  input
    .payload()
    .value()
    .get("repository_checks")
    .and_then(|value| {
      if uses_project_check_plan(schema) {
        parse_project_checks(value)
      } else {
        parse_repository_checks(value, requires_repository_targets(schema))
      }
    })
    .ok_or_else(ApplicationError::invalid)
}

fn report_has_expected_classes(
  report: &FactoryProtectedValidationReport,
  protected: &[FactoryKey],
  repository: &[RepositoryCheck],
  require_targets: bool,
) -> bool {
  combined_verification_classes(protected, repository).is_ok_and(|expected| {
    report.classes.iter().map(|item| &item.class).eq(&expected)
      && report.classes.iter().all(|item| {
        item.diagnostics_are_valid()
          && match repository.iter().find(|check| check.class == item.class) {
            Some(check) => {
              item.assertions.is_empty()
                && (item.outcome != DeterministicGateOutcome::Failed
                  || item
                    .repository_failure
                    .as_ref()
                    .is_some_and(|failure| failure.argv == check.argv))
                && if require_targets {
                  report_matches_repository_targets(item, check)
                } else {
                  item.repository_targets.is_empty()
                }
            }
            None => item.repository_failure.is_none() && item.repository_targets.is_empty(),
          }
      })
  })
}

fn repository_target_names_match(item: &FactoryProtectedValidationClassResult, check: &RepositoryCheck) -> bool {
  item
    .repository_targets
    .iter()
    .map(|row| row.target.as_str())
    .eq(check.argv.iter().skip(3).map(String::as_str))
}

fn report_matches_repository_targets(item: &FactoryProtectedValidationClassResult, check: &RepositoryCheck) -> bool {
  use DeterministicGateOutcome::{Failed, Indeterminate, Passed};
  if !repository_target_names_match(item, check) {
    return false;
  }
  // An unavailable target takes precedence, but the remaining observations
  // still describe what ran against this exact candidate.
  let mut first_failure = None;
  let mut last_unavailable = None;
  for row in &item.repository_targets {
    match (row.outcome, row.failure, row.preparation_failure) {
      (Passed, None, None) => (),
      (Failed, Some(reason), None) => {
        first_failure.get_or_insert(reason);
      }
      (Indeterminate, None, Some(reason)) => last_unavailable = Some(reason),
      _ => return false,
    }
  }
  if let Some(reason) = last_unavailable {
    item.outcome == Indeterminate && item.preparation_failure == Some(reason)
  } else if let Some(reason) = first_failure {
    item.outcome == Failed
      && item
        .repository_failure
        .as_ref()
        .is_some_and(|failure| failure.reason == reason)
  } else {
    item.outcome == Passed
  }
}
pub use octacity_server_factory::CommandClassResult as FactoryProtectedValidationClassResult;
/// Closed aggregate report emitted by the selected trusted validation command.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryProtectedValidationReport {
  /// Exact accepted implementation ChangeSet.
  pub changeset_id: ChangeSetId,
  /// Exact implementation revision and content identity.
  pub candidate: CandidateSubject,
  /// Exact private test inventory identity.
  pub tests: FactoryArtifactReference,
  /// Digest of both complete materialized inputs, including every test source.
  pub input_digest: FactoryDigest,
  /// Canonical complete declared-class outcomes, with no unbounded diagnostics.
  pub classes: Vec<FactoryProtectedValidationClassResult>,
}
impl FactoryProtectedValidationReport {
  pub(super) fn verdict(&self) -> DeterministicGateOutcome {
    if self
      .classes
      .iter()
      .any(|item| item.outcome == DeterministicGateOutcome::Failed)
    {
      DeterministicGateOutcome::Failed
    } else if self
      .classes
      .iter()
      .any(|item| item.outcome == DeterministicGateOutcome::Indeterminate)
    {
      DeterministicGateOutcome::Indeterminate
    } else {
      DeterministicGateOutcome::Passed
    }
  }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct VerifiedFactoryChecks {
  pub(crate) candidate_revision: octacity_server_domain::ImmutableRevision,
  pub(crate) protected_checks_passed: bool,
  pub(crate) passed_public_targets: Vec<String>,
}

/// A report whose verdict matches the selected candidate, pinned inputs and retained evidence.
pub(crate) struct VerifiedFactoryValidation {
  report: FactoryProtectedValidationReport,
  repository: Vec<RepositoryCheck>,
  require_targets: bool,
  project_plan: bool,
}

impl VerifiedFactoryValidation {
  /// Projects only facts eligible for public disclosure, in the frozen plan's order.
  pub(crate) fn public_checks(&self) -> VerifiedFactoryChecks {
    VerifiedFactoryChecks {
      candidate_revision: self.report.candidate.candidate_revision().clone(),
      protected_checks_passed: self.report.classes.len() > self.repository.len(),
      passed_public_targets: if self.require_targets {
        self
          .repository
          .iter()
          .filter_map(|check| self.report.classes.iter().find(|class| class.class == check.class))
          .flat_map(|class| class.repository_targets.iter().map(|result| result.target.clone()))
          .collect()
      } else if self.project_plan {
        self.repository.iter().map(|check| check.class.to_string()).collect()
      } else {
        Vec::new()
      },
    }
  }
}

/// Checks the retained verdict and its evidence against the exact candidate.
pub(crate) fn verify_factory_validation(
  record: &FlowNodeRecord,
  facts_output: &str,
  candidate: &CandidateSubject,
) -> Option<VerifiedFactoryValidation> {
  let primary = record.primary_build_output()?;
  let report = FactoryProtectedValidationReport::deserialize(record.payload().value()).ok()?;
  let facts = ValidationFacts::from_record(record, facts_output)?;
  let repository = repository_checks(record.input()).ok()?;
  let require_targets = requires_repository_targets(record.input().payload().schema());
  (report.candidate == *candidate
    && !report.classes.is_empty()
    && report_has_expected_classes(&report, &facts.covered_classes, &repository, require_targets)
    && report
      .classes
      .iter()
      .all(|item| item.outcome == DeterministicGateOutcome::Passed)
    && record.input().digest().is_ok_and(|digest| {
      facts.accepts(candidate, primary.artifact.content_digest(), digest) && facts.protected_inventory == report.tests
    }))
  .then_some(VerifiedFactoryValidation {
    report,
    repository,
    require_targets,
    project_plan: uses_project_check_plan(record.input().payload().schema()),
  })
}

pub(super) fn readonly_test_mounts(intent: &FlowBuildIntent) -> bool {
  !intent.permissions().mounts().any(|mount| {
    mount.mode() != MountMode::ReadOnly
      && [
        octacity_protocol::FACTORY_SOURCE_ROOT,
        octacity_protocol::PROTECTED_INPUT_ROOT,
      ]
      .iter()
      .any(|protected| {
        let root = mount.root().as_str();
        root == "/"
          || root == *protected
          || protected.strip_prefix(root).is_some_and(|rest| rest.starts_with('/'))
          || root.strip_prefix(protected).is_some_and(|rest| rest.starts_with('/'))
      })
  })
}
/// Combines inputs only for a command node with explicit candidate and test selections.
/// No model invocation or predecessor pointer can implicitly acquire these files.
pub fn factory_protected_validation_materialization(
  request: FactoryProtectedValidationRequest<'_>,
) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
  let subject = request
    .intent
    .input()
    .exact_resource()
    .map_err(|_| ApplicationError::invalid())?;
  materialize_with_verified_tests(request, subject, false)
}

/// Combines the new candidate only with tests whose original subject was independently verified.
pub(super) fn materialize_with_verified_tests(
  request: FactoryProtectedValidationRequest<'_>,
  test_subject: &octacity_server_factory::ExactSubject,
  historical_tests: bool,
) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
  let invalid = ApplicationError::invalid;
  let deliverable_contract = match (
    request.intent.profile().capture_deliverables.as_ref(),
    request.deliverables,
  ) {
    (None, None) => None,
    (Some(_), Some(proof)) => {
      proof.verify_selection(request.intent, request.candidate, request.candidate_manifest)?;
      proof.verify_selected_protected(request.tests, test_subject)?;
      Some(proof.contract().digest().map_err(|_| invalid())?)
    }
    _ => return Err(invalid()),
  };
  if request.intent.node().node_kind() != FlowNodeKind::BuildCommand || !readonly_test_mounts(request.intent) {
    return Err(invalid());
  }
  let capture = factory_node_candidate_materialization(
    request.intent.input(),
    request.candidate,
    request.candidate_bundle,
    request.candidate_manifest,
    request.observed_at,
  )
  .map_err(|_| invalid())?;
  let mut inputs = super::factory_protected_tests::materialize_selected_tests(
    request.intent.input(),
    test_subject,
    request.tests,
    request.test_manifest,
    request.test_files,
    request.observed_at,
  )?;
  inputs.extend(capture.wire_inputs().1);
  inputs.sort_by(|a, b| a.artifact_id.cmp(&b.artifact_id));
  ProtectedInputManifestV3 { inputs: inputs.clone() }
    .validate()
    .map_err(|_| invalid())?;
  let repository_checks = repository_checks(request.intent.input())?;
  combined_verification_classes(request.tests.plan().classes(), &repository_checks)?;
  let materialized = FactoryProtectedValidationMaterialization {
    input: request.intent.input().clone(),
    candidate: request.candidate.clone(),
    capture,
    tests: request.tests.clone(),
    tests_retained_until: super::factory_protected_tests::protected_test_retention(
      request.test_manifest,
      request.test_files,
    ),
    historical_tests,
    inputs,
    deliverable_contract,
    repository_checks,
  };
  materialized.wire_inputs(&[])?;
  Ok(materialized)
}
impl FactoryProtectedValidationMaterialization {
  #[cfg(test)]
  pub(super) fn with_fixture_test_retention(mut self, until: Timestamp, historical: bool) -> Self {
    self.tests_retained_until = Some(until);
    self.historical_tests = historical;
    self
  }

  fn report_subject_matches(&self, report: &FactoryProtectedValidationReport) -> bool {
    report.changeset_id == self.candidate.id()
      && report.candidate == *self.candidate.subject()
      && report.tests == *self.tests.artifact()
      && self.input_digest().is_ok_and(|digest| digest == report.input_digest)
  }

  pub(super) fn repository_check_rejection(
    &self,
    report: &FactoryProtectedValidationReport,
  ) -> Option<FlowResultRejection> {
    if self.repository_checks.is_empty()
      || report.classes.len() > octacity_server_factory::MAX_TASK_ARTIFACTS
      || !self.report_subject_matches(report)
    {
      return None;
    }
    let protected = self.tests.plan().classes();
    let mut missing = vec![];
    let mut duplicated = vec![];
    for check in &self.repository_checks {
      match report.classes.iter().filter(|row| row.class == check.class).count() {
        0 => missing.push(check.class.clone()),
        1 => (),
        _ => duplicated.push(check.class.clone()),
      }
    }
    let unexpected = report
      .classes
      .iter()
      .filter(|row| {
        !protected.contains(&row.class) && !self.repository_checks.iter().any(|check| check.class == row.class)
      })
      .count();
    if !missing.is_empty() || !duplicated.is_empty() || unexpected != 0 {
      return Some(FlowResultRejection::RepositoryChecks {
        missing,
        duplicated,
        unexpected,
      });
    }
    (requires_repository_targets(self.input.payload().schema())
      && self.repository_checks.iter().any(|check| {
        !report
          .classes
          .iter()
          .any(|row| row.class == check.class && repository_target_names_match(row, check))
      }))
    .then_some(FlowResultRejection::RepositoryCheckTargets)
  }

  /// Diagnose an empty per-target report that the pinned schema rejects before validation.
  /// Only the diagnostic is returned. The original bytes remain ineligible as Build output.
  pub(crate) fn empty_repository_targets_rejection(
    &self,
    schema: &FlowDataSchema,
    value: &serde_json::Value,
  ) -> Option<FlowResultRejection> {
    let has_empty_targets = |row: &serde_json::Value| row["repository_targets"].as_array().is_some_and(Vec::is_empty);
    if !requires_repository_targets(self.input.payload().schema())
      || !value["classes"].as_array()?.iter().any(has_empty_targets)
    {
      return None;
    }
    // Validate the rest of the report using the existing schema and the same proof as for omitted targets.
    let mut diagnostic = value.clone();
    for row in diagnostic["classes"].as_array_mut()? {
      if has_empty_targets(row) {
        row.as_object_mut()?.remove("repository_targets");
      }
    }
    if schema.rejection(&diagnostic).is_some() {
      return None;
    }
    let report = serde_json::from_value(diagnostic).ok()?;
    self.repository_check_rejection(&report)
  }

  pub(crate) fn command_invocation_bytes(&self) -> Result<Vec<u8>, ApplicationError> {
    let mut invocation = serde_json::json!({
      "changeset_id": self.candidate.id(),
      "candidate": self.candidate.subject(),
      "tests": self.tests.artifact(),
      "input_digest": self.input_digest()?,
      "classes": self.tests.plan().classes(),
    });
    if !self.repository_checks.is_empty() {
      invocation["repository_checks"] =
        serde_json::to_value(&self.repository_checks).map_err(|_| ApplicationError::invalid())?;
    }
    serde_json::to_vec(&invocation).map_err(|_| ApplicationError::invalid())
  }
  /// Assembles candidate/test inputs with the compiler's actual managed documents.
  /// All non-source inputs must fit the pinned plan's reserved slots before signing;
  /// the complete manifest is also checked for count, byte and destination collisions.
  pub fn wire_inputs(
    &self,
    managed_inputs: &[ProtectedInputV3],
  ) -> Result<(ChangeSetMaterializationV3, Vec<ProtectedInputV3>), ApplicationError> {
    let mut inputs = self.inputs.clone();
    inputs.extend_from_slice(managed_inputs);
    if inputs.len().saturating_sub(self.tests.files().len()) > usize::from(self.tests.plan().reserved_inputs()) {
      return Err(ApplicationError::invalid());
    }
    inputs.sort_by(|a, b| a.artifact_id.cmp(&b.artifact_id));
    ProtectedInputManifestV3 { inputs: inputs.clone() }
      .validate()
      .map_err(|_| ApplicationError::invalid())?;
    Ok((self.capture.wire_inputs().0, inputs))
  }
  /// Binds the candidate, complete immutable test plan and every downloaded file.
  /// Excludes transport capabilities, Job identities and observation clocks.
  pub fn input_digest(&self) -> Result<FactoryDigest, ApplicationError> {
    let mut value = serde_json::json!({"candidate":self.candidate,"tests":self.tests.digest().map_err(|_|ApplicationError::invalid())?,"inputs":self.inputs,"deliverable_contract":self.deliverable_contract});
    if !self.repository_checks.is_empty() {
      value["repository_checks"] =
        serde_json::to_value(&self.repository_checks).map_err(|_| ApplicationError::invalid())?;
    }
    Ok(FactoryDigest::content_sha256(
      &serde_json::to_vec(&value).map_err(|_| ApplicationError::invalid())?,
    ))
  }
  /// Validates exact subject and class completeness before accepting any outcome.
  pub fn verify_report(
    &self,
    report: &FactoryProtectedValidationReport,
  ) -> Result<DeterministicGateOutcome, ApplicationError> {
    if !self.report_subject_matches(report)
      || !report_has_expected_classes(
        report,
        self.tests.plan().classes(),
        &self.repository_checks,
        requires_repository_targets(self.input.payload().schema()),
      )
    {
      return Err(ApplicationError::invalid());
    }
    Ok(report.verdict())
  }
  pub(crate) fn verify_facts(
    &self,
    report: &FactoryProtectedValidationReport,
    report_digest: FactoryDigest,
    value: &serde_json::Value,
    fresh_until: Timestamp,
    at: Timestamp,
  ) -> Result<Timestamp, ApplicationError> {
    let expires = self.verify_facts_identity(report, report_digest, value, fresh_until)?;
    if expires <= at {
      return Err(ApplicationError::invalid());
    }
    Ok(expires)
  }
  pub(super) fn verify_facts_identity(
    &self,
    report: &FactoryProtectedValidationReport,
    report_digest: FactoryDigest,
    value: &serde_json::Value,
    fresh_until: Timestamp,
  ) -> Result<Timestamp, ApplicationError> {
    let facts = ValidationFacts::deserialize(value).map_err(|_| ApplicationError::invalid())?;
    if !facts.accepts(
      &report.candidate,
      report_digest,
      self.input.digest().map_err(|_| ApplicationError::invalid())?,
    ) || facts.protected_inventory != report.tests
      || facts.covered_classes != self.tests.plan().classes()
      || facts.fresh_until > fresh_until
      || self.retained_until().is_some_and(|until| facts.fresh_until > until)
    {
      return Err(ApplicationError::invalid());
    }
    Ok(facts.fresh_until)
  }
  pub(crate) fn input(&self) -> &FlowNodeInput {
    &self.input
  }
  pub(crate) fn candidate(&self) -> &ChangeSet {
    &self.candidate
  }
  pub(crate) fn retained_until(&self) -> Option<Timestamp> {
    self
      .tests_retained_until
      .into_iter()
      .chain(self.capture.bundle.retention.delete_after())
      .chain(self.capture.manifest.retention.delete_after())
      .min()
  }
  pub(crate) fn verify_retention_at(&self, at: Timestamp) -> Result<(), ApplicationError> {
    super::factory_protected_test_context::verify_protected_test_retention(
      self.tests_retained_until,
      self.historical_tests,
      at,
    )?;
    if self.retained_until().is_some_and(|until| at >= until) {
      return Err(ApplicationError::invalid());
    }
    Ok(())
  }
  /// Qualifies input retention and result freshness at the same instant.
  /// Input loss takes precedence because it can also bound the result lifetime.
  pub(crate) fn expiry_rejection_at(
    &self,
    at: Timestamp,
    fresh_until: Timestamp,
  ) -> Result<Option<FlowResultRejection>, ApplicationError> {
    Ok(
      self
        .input_expiry_rejection_at(at)?
        .or_else(|| (at >= fresh_until).then_some(FlowResultRejection::ValidationEvidenceExpired)),
    )
  }
  pub(super) fn input_expiry_rejection_at(
    &self,
    at: Timestamp,
  ) -> Result<Option<FlowResultRejection>, ApplicationError> {
    match self.verify_retention_at(at) {
      Ok(()) => Ok(None),
      Err(error) => error.validation_input_rejection().map(Some).ok_or(error),
    }
  }
  pub(crate) fn artifact_inputs(&self) -> Result<Vec<FactoryArtifactReference>, ApplicationError> {
    self
      .inputs
      .iter()
      .map(|input| {
        FactoryArtifactReference::new(
          input.artifact_id.parse().map_err(|_| ApplicationError::invalid())?,
          input.sha256.parse().map_err(|_| ApplicationError::invalid())?,
          input.size_bytes,
        )
        .map_err(|_| ApplicationError::invalid())
      })
      .collect()
  }
}

/// Publishes deterministic evidence only from an exact ordinary Build completion.
/// The selected closed report is checked against both complete materializations;
/// the Evidence Manifest retains every immutable Artifact input identity. The exact
/// qualification requirement is revalidated from retained facts and limits freshness.
pub fn construct_factory_protected_validation_evidence_manifest(
  id: octacity_server_factory::EvidenceManifestId,
  materialized: &FactoryProtectedValidationMaterialization,
  completed: &crate::FactoryNodeBuildCompletion,
  document: &crate::FactoryNodeBuildOutputDocument,
  requirement: &octacity_server_factory::EvidenceRequirement,
  facts_requirement: &octacity_server_factory::EvidenceRequirement,
  at: Timestamp,
) -> Result<octacity_server_factory::EvidenceManifest, ApplicationError> {
  let invalid = ApplicationError::invalid;
  if completed.record.input() != materialized.input()
    || requirement.output_kind() != octacity_server_factory::EvidenceOutputKind::Report
    || document.schema != *requirement.schema()
    || document.tool != *requirement.tool()
    || document.plugin != *requirement.plugin()
    || document.record.identity().logical_name.as_str() != requirement.kind().as_str()
  {
    return Err(invalid());
  }
  let report: FactoryProtectedValidationReport = serde_json::from_slice(&document.bytes).map_err(|_| invalid())?;
  let outcome = materialized.verify_report(&report)?;
  let proof = completed
    .record
    .build_provenance()
    .and_then(|proof| proof.outputs().iter().find(|output| output.name == *requirement.kind()))
    .ok_or_else(invalid)?;
  let facts = completed
    .record
    .build_provenance()
    .and_then(|provenance| {
      provenance
        .outputs()
        .iter()
        .find(|output| output.name == *facts_requirement.kind())
    })
    .ok_or_else(invalid)?;
  if facts_requirement.output_kind() != octacity_server_factory::EvidenceOutputKind::Report
    || facts.output_kind != facts_requirement.output_kind()
    || facts.schema != *facts_requirement.schema()
    || facts.producer.tool() != facts_requirement.tool()
    || facts.producer.plugin() != facts_requirement.plugin()
    || facts.verified_at > at
  {
    return Err(invalid());
  }
  let facts_value = facts.data.as_ref().ok_or_else(invalid)?.payload().value();
  let fresh_until = materialized.verify_facts(
    &report,
    FactoryDigest::content_sha256(&document.bytes),
    facts_value,
    proof.fresh_until.min(facts.fresh_until),
    at,
  )?;
  let attestation = crate::FactoryEvidenceAttestation::new(
    materialized.candidate().subject().clone(),
    requirement.kind().clone(),
    requirement.schema().clone(),
    requirement.tool().clone(),
    requirement.plugin().clone(),
    outcome,
    fresh_until,
  );
  let verified = crate::VerifiedFactoryEvidence::new(document.record.clone(), &document.bytes, attestation)
    .map_err(|_| invalid())?;
  crate::construct_factory_evidence_manifest(
    id,
    materialized.candidate(),
    completed,
    vec![requirement.clone()],
    vec![verified],
    at,
  )
  .map_err(|_| invalid())?
  .with_inputs(materialized.artifact_inputs()?)
  .map_err(|_| invalid())
}
