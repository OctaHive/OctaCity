//! Candidate Context is selected from content-bound accepted history, never repository coincidence.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

impl FlowNodeInput {
  /// Resolves a candidate only through the exact result sources and caller selected by this input.
  /// Unrelated journal publications and control predecessors confer no provenance.
  pub fn select_context_candidate(
    &self,
    records: &[FlowNodeRecord],
    inputs: &[FlowNodeInput],
    revision: &octacity_server_domain::ImmutableRevision,
  ) -> Result<crate::CandidateSubject, FactoryError> {
    let resource = self.exact_resource()?;
    let records = records
      .iter()
      .map(|record| (record.node_attempt_id(), record))
      .collect::<BTreeMap<_, _>>();
    let inputs = inputs
      .iter()
      .map(|input| Ok((input.digest()?, input)))
      .collect::<Result<BTreeMap<_, _>, FactoryError>>()?;
    let mut pending = vec![self];
    let mut seen_inputs = BTreeSet::new();
    let mut seen_records = BTreeSet::new();
    let mut selected = None;
    while let Some(input) = pending.pop() {
      if !seen_inputs.insert(input.digest()?) {
        continue;
      }
      if let Some(caller) = input.caller_input_digest() {
        pending.push(inputs.get(&caller).copied().ok_or_else(invalid)?);
      }
      for source in input.sources() {
        let record = records.get(&source.node_attempt_id()).ok_or_else(invalid)?;
        if record.digest()? != source.digest() {
          return Err(invalid());
        }
        if !seen_records.insert(source.node_attempt_id()) {
          continue;
        }
        if let Some(candidate) = record
          .discovery()
          .and_then(crate::FlowDiscoveryFacts::published_candidate)
          .filter(|candidate| candidate.exact() == resource && candidate.candidate_revision() == revision)
        {
          if selected.as_ref().is_some_and(|other| other != candidate) {
            return Err(invalid());
          }
          selected = Some(candidate.clone());
        }
        pending.push(record.input());
      }
    }
    selected.ok_or_else(invalid)
  }

  pub(super) fn with_context_candidate(
    mut self,
    admitted: &AdmittedFlow,
    records: &[FlowNodeRecord],
    inputs: &[FlowNodeInput],
  ) -> Result<Self, FactoryError> {
    if matches!(self.code.as_deref(), Some(FlowNodeCode::Source { subject, .. })
      if matches!(subject.as_ref(), crate::FactoryTaskSubject::Exact(_)))
      && let Some(revision) = admitted
        .closure()
        .definition(self.definition)
        .and_then(|definition| definition.node(&self.node))
        .and_then(crate::FlowNodeDefinition::context_binding)
        .map(|binding| binding.candidate_revision(&self.payload))
        .transpose()?
        .flatten()
    {
      self.context_candidate = Some(Box::new(self.select_context_candidate(records, inputs, &revision)?));
    }
    Ok(self)
  }

  pub(super) fn verify_context_candidate(&self, admitted: &AdmittedFlow) -> Result<(), FactoryError> {
    if let Some(candidate) = self.context_candidate.as_deref() {
      self.context_subject()?;
      let requested = admitted
        .closure()
        .definition(self.definition)
        .and_then(|definition| definition.node(&self.node))
        .and_then(crate::FlowNodeDefinition::context_binding)
        .ok_or_else(invalid)?
        .candidate_revision(&self.payload)?;
      if requested.as_ref() != Some(candidate.candidate_revision()) {
        return Err(invalid());
      }
    }
    Ok(())
  }

  /// Subject of the selected Context, independently of the attached code resource.
  /// Base-bound rework carries a separately proven candidate without widening code access.
  pub fn context_subject(&self) -> Result<crate::FactoryTaskSubject, FactoryError> {
    match self.context_candidate.as_deref() {
      None => self.task_subject(),
      Some(candidate)
        if matches!(self.code.as_deref(), Some(FlowNodeCode::Source { subject, .. })
        if matches!(subject.as_ref(), crate::FactoryTaskSubject::Exact(_)))
          && self.matches_candidate_resource(candidate) =>
      {
        Ok(crate::FactoryTaskSubject::Candidate(candidate.clone()))
      }
      Some(_) => Err(invalid()),
    }
  }
}
