//! Common evidence-backed stage conclusion, independent of provider search schemas.
use serde::Deserialize;
use serde_json::{Value, json};

use super::mcp_issue_retry::{
  COVERAGE_CONTENT_INDEX, COVERAGE_POINTER, IssueSearch, LookupFailure, is_issue_search, observation_sequence,
};
use super::{FactoryMcpBoundCapture, FactoryMcpCallStatus, FactoryMcpEvidenceReference, FactoryNativeCaptureStatus};
use crate::ApplicationError;
use octacity_server_factory::{FlowDataMapping, FlowValueMapping, ImmutableReference, MAX_FLOW_DATA_BYTES};

/// Explicit independent result-verifier pin, selectable through ordinary Build bindings.
pub fn factory_mcp_evidence_verifier() -> octacity_server_factory::ImmutableReference {
  use octacity_server_factory::{FactoryDigest, FactoryKey, ImmutableReference};
  ImmutableReference::new(
    FactoryKey::new("native-mcp-evidence").expect("static identity"),
    FactoryKey::new("v1").expect("static version"),
    FactoryDigest::content_sha256(b"octacity.factory.native-mcp-evidence.v1"),
  )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObservedClaim {
  connection: String,
  tool: String,
  arguments_json: String,
  pointer: String,
  #[serde(default)]
  json_text: Option<usize>,
  value_json: String,
  #[serde(default)]
  reference: Option<FactoryMcpEvidenceReference>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Conclusion {
  assessment: Value,
  #[serde(default)]
  evidence: Vec<FactoryMcpEvidenceReference>,
  claims: Vec<ObservedClaim>,
  // A model may echo this field; its contents never establish verification facts.
  #[serde(default, rename = "verification")]
  _untrusted_verification: Option<Value>,
}

impl FactoryMcpBoundCapture<'_> {
  /// Verifies exact response/value references, then supplies owner-generated provenance.
  /// Observed candidate fields do not establish a business duplicate or global absence;
  /// the configured stage gate separately evaluates those evidence obligations.
  pub fn verify_conclusion(&self, value: Value) -> Result<Value, ApplicationError> {
    self.verify(value, false)
  }

  /// Selects the retry policy using the pinned output contract, before accepting any model claims.
  pub(crate) fn verify_conclusion_for_schema(
    &self,
    value: Value,
    schema: &ImmutableReference,
  ) -> Result<Value, ApplicationError> {
    let recover_issue_search = schema.identity().as_str() == "factory.triage.eligibility_observations"
        && schema.version().as_str() == "v3"
        // The released contract, including the closed lookup facts consumed by the v5 gate.
        && schema.digest().to_string() == "e41b0ab5d231159e6b84093b8dcfe5d8816fcd66c76d8096b7d235fb38c82c58";
    self.verify(value, recover_issue_search)
  }

  fn verify(&self, value: Value, recover_issue_search: bool) -> Result<Value, ApplicationError> {
    let invalid = ApplicationError::invalid;
    validate_safe_json(&value)?;
    let conclusion: Conclusion = serde_json::from_value(value).map_err(|_| invalid())?;
    if conclusion.evidence.len() > super::mcp::MAX_FACTORY_MCP_CAPTURE_CALLS
      || conclusion.claims.len() > super::mcp::MAX_FACTORY_MCP_CAPTURE_CALLS
    {
      return Err(invalid());
    }
    let mut successful = !conclusion.claims.is_empty() && self.capture.status() == FactoryNativeCaptureStatus::Complete;
    for (index, reference) in conclusion.evidence.iter().enumerate() {
      if conclusion.evidence[..index].contains(reference) {
        return Err(invalid());
      }
      let call = self.capture.resolve_evidence(reference)?;
      successful &= recover_issue_search || call.status() == FactoryMcpCallStatus::Completed;
    }
    let mut evidence = conclusion.evidence;
    let mut claims = Vec::new();
    let calls = self.capture.mcp_calls();
    let search = recover_issue_search.then(|| IssueSearch::from_calls(calls));
    let mut complete_search_claim = false;
    for claim in conclusion.claims {
      let arguments: Value = serde_json::from_str(&claim.arguments_json).map_err(|_| invalid())?;
      let wanted: Value = serde_json::from_str(&claim.value_json).map_err(|_| invalid())?;
      validate_safe_json(&arguments)?;
      validate_safe_json(&wanted)?;
      validate_pointer(&claim.pointer)?;
      let search_reply = search
        .as_ref()
        .filter(|_| is_issue_search(&claim.connection, &claim.tool) && claim.json_text == Some(COVERAGE_CONTENT_INDEX));
      let mut matching = self.capture.mcp_calls().iter().filter(|call| {
        call.connection() == claim.connection
          && call.tool() == claim.tool
          && call.arguments() == &arguments
          && match search_reply {
            Some(search) => search.reply(call).and_then(|reply| reply.pointer(&claim.pointer)) == Some(&wanted),
            None => selected_value(call, &claim.pointer, claim.json_text).as_ref() == Some(&wanted),
          }
      });
      let reference_matches =
        |call: &super::FactoryMcpCallObservation| claim.reference.as_ref().is_none_or(|pin| pin == &call.reference());
      let call = if let Some(search) = search_reply
        && claim.pointer == COVERAGE_POINTER
        && wanted.is_boolean()
      {
        // Repeated page replies can report the same coverage. Preserve exact
        // provenance and count coverage only for the current terminal page.
        let call = matching
          .filter(|call| call.status() == FactoryMcpCallStatus::Completed && reference_matches(call))
          .max_by_key(|call| observation_sequence(call))
          .ok_or_else(invalid)?;
        complete_search_claim |= search.is_terminal(call);
        call
      } else {
        let call = matching.next().ok_or_else(invalid)?;
        if matching.next().is_some() || !reference_matches(call) {
          return Err(invalid());
        }
        call
      };
      successful &= call.status() == FactoryMcpCallStatus::Completed;
      let reference = call.reference();
      if !evidence.contains(&reference) {
        evidence.push(reference.clone());
      }
      let mut retained_claim = json!({"reference":reference,"connection":call.connection(),"tool":call.tool(),
        "arguments_json":serde_json::to_string(call.arguments()).map_err(|_| invalid())?,"pointer":claim.pointer,
        "value_json":serde_json::to_string(&wanted).map_err(|_| invalid())?});
      if let Some(index) = claim.json_text {
        retained_claim["json_text"] = json!(index);
      }
      claims.push(retained_claim);
    }
    let failure = search.as_ref().and_then(|search| search.failure(calls));
    successful &= failure.is_none();
    let coverage = if !recover_issue_search {
      "unknown"
    } else if complete_search_claim && failure != Some(LookupFailure::SearchFailed) {
      "complete"
    } else if search.as_ref().is_some_and(IssueSearch::saw_search) {
      "unknown"
    } else {
      "not_checked"
    };
    let trace = self.capture.trace();
    let provenance = self.capture.provenance();
    let mut value = json!({"assessment":conclusion.assessment,"evidence":evidence,"claims":claims,
    "verification":{
      "status":if successful {"observed"} else {"needs_review"}, "coverage":coverage,
      "global_absence_proven":false,"duplicate_proven":false,
      "invocation":self.invocation(),"node_attempt_id":self.node(),
      "producer":{"build_id":trace.build_id,"attempt_id":trace.attempt_id,"job_id":trace.job_id},
      "trace_artifact_id":trace.artifact_id,"trace_digest":trace.digest.to_string(),
      "provenance_artifact_id":provenance.artifact_id,"provenance_digest":provenance.digest.to_string(),
      "capture_status":self.capture.status(),"observations":self.observations(),
    }});
    if let Some(failure) = failure {
      value["verification"]["failure"] = json!(failure);
    }
    validate_safe_json(&value)?;
    Ok(value)
  }
}

fn validate_pointer(pointer: &str) -> Result<(), ApplicationError> {
  FlowDataMapping::new(FlowValueMapping::Pointer { path: pointer.into() })
    .map(|_| ())
    .map_err(|_| ApplicationError::invalid())
}

fn selected_value(call: &super::FactoryMcpCallObservation, pointer: &str, json_text: Option<usize>) -> Option<Value> {
  match json_text {
    Some(index) => call.json_text(index)?.pointer(pointer).cloned(),
    None => call.result()?.pointer(pointer).cloned(),
  }
}

// JSON held inside native text/model strings becomes a new value after decoding.
// Apply the same safety owner before and after that transformation.
fn validate_safe_json(value: &Value) -> Result<(), ApplicationError> {
  let encoded = serde_json::to_string(value).map_err(|_| ApplicationError::invalid())?;
  if encoded.len() > MAX_FLOW_DATA_BYTES || octacity_server_factory::contains_sensitive_material(&encoded) {
    return Err(ApplicationError::invalid());
  }
  Ok(())
}
