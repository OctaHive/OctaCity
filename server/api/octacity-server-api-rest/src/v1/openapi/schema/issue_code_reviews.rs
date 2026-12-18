//! Closed review references and retained facts, independent of provider wire objects.
use super::super::*;
pub(super) fn insert(schemas: &mut Map<String, Value>) {
  let id = || json!({"type":"string","format":"uuid"});
  let digest = || schema_ref("FactoryDigest");
  let native = || json!({"type":"string","minLength":1,"maxLength":octacity_server_application::MAX_EXTERNAL_WORK_IDENTITY_BYTES,"x-max-utf8-bytes":octacity_server_application::MAX_EXTERNAL_WORK_IDENTITY_BYTES});
  schemas.insert(
    "IssueCodeReviewSelection".into(),
    object(
      [
        ("source", schema_ref("WorkSourceBinding")),
        (
          "item",
          object([("resource", native()), ("item", native())], &["resource", "item"]),
        ),
      ],
      &["source", "item"],
    ),
  );
  schemas.insert(
    "IssueCodeReviewBinding".into(),
    object(
      [
        ("association", schema_ref("IssueWorkAssociation")),
        ("record", digest()),
        ("candidate", schema_ref("FactoryCandidateSubject")),
      ],
      &["association", "record", "candidate"],
    ),
  );
  schemas.insert(
    "AttachIssueCodeReviewRequest".into(),
    object(
      [
        ("selection", schema_ref("IssueCodeReviewSelection")),
        ("binding", nullable(schema_ref("IssueCodeReviewBinding"))),
      ],
      &["selection"],
    ),
  );
  schemas.insert(
    "IssueCodeReviewProvenance".into(),
    json!({"oneOf":[
      object([("kind",string_enum(&["explicit"])),("actor",schema_ref("AuditActor"))],&["kind","actor"]),
      object([("kind",string_enum(&["delivery"])),("receipt",digest())],&["kind","receipt"])
    ]}),
  );
  schemas.insert(
    "IssueCodeReviewAssociation".into(),
    object(
      [
        ("id", digest()),
        ("sequence", positive_integer()),
        ("project_id", id()),
        ("issue_id", id()),
        ("selection", schema_ref("IssueCodeReviewSelection")),
        ("binding", nullable(schema_ref("IssueCodeReviewBinding"))),
        ("provenance", schema_ref("IssueCodeReviewProvenance")),
        ("attached_at", non_negative_integer()),
      ],
      &[
        "id",
        "sequence",
        "project_id",
        "issue_id",
        "selection",
        "binding",
        "provenance",
        "attached_at",
      ],
    ),
  );
  schemas.insert(
    "IssueCodeReviewOutcome".into(),
    object(
      [
        ("disposition", schema_ref("MutationDisposition")),
        ("association", schema_ref("IssueCodeReviewAssociation")),
      ],
      &["disposition", "association"],
    ),
  );
  let text = || json!({"type":"string","minLength":1,"maxLength":octacity_server_application::MAX_FACTORY_SAFE_TEXT_BYTES,"x-max-utf8-bytes":octacity_server_application::MAX_FACTORY_SAFE_TEXT_BYTES});
  let revision = || json!({"type":"string","minLength":1,"maxLength":octacity_server_application::MAX_IMMUTABLE_REVISION_BYTES,"x-max-utf8-bytes":octacity_server_application::MAX_IMMUTABLE_REVISION_BYTES});
  schemas.insert("IssueCodeReviewAvailability".into(),json!({"type":"string","enum":["available","blocked"],"description":"Current protected read authority only. Retained observations can be stale even when available; GET never contacts the provider."}));
  schemas.insert(
    "IssueCodeReviewObservation".into(),
    object(
      [
        ("selection", schema_ref("IssueCodeReviewSelection")),
        ("observed_at", non_negative_integer()),
        ("title", nullable(text())),
        ("number", nullable(text())),
        ("url", nullable(text())),
        ("author", nullable(text())),
        ("state", nullable(string_enum(&["open", "closed", "merged"]))),
        ("draft", nullable(boolean())),
        ("head", nullable(revision())),
        ("base", nullable(revision())),
        ("changed_files", nullable(non_negative_integer())),
        ("additions", nullable(non_negative_integer())),
        ("deletions", nullable(non_negative_integer())),
        ("review", nullable(text())),
        ("checks", nullable(text())),
      ],
      &[
        "selection",
        "observed_at",
        "title",
        "number",
        "url",
        "author",
        "state",
        "draft",
        "head",
        "base",
        "changed_files",
        "additions",
        "deletions",
        "review",
        "checks",
      ],
    ),
  );
  schemas.insert(
    "IssueCodeReviewProjection".into(),
    object(
      [
        ("association", schema_ref("IssueCodeReviewAssociation")),
        ("observation", nullable(schema_ref("IssueCodeReviewObservation"))),
        ("availability", schema_ref("IssueCodeReviewAvailability")),
        ("continuation", schema_ref("IssuePrContinuation")),
      ],
      &["association", "observation", "availability"],
    ),
  );
  let reasons = || {
    json!({"type":"array","maxItems":2,"uniqueItems":true,
    "items":string_enum(&["human_review","required_check"])})
  };
  let block = || {
    string_enum(&[
      "observation_unavailable",
      "read_blocked",
      "round_limit",
      "launch_policy_denied",
      "checkout_mismatch",
      "admission_unavailable",
      "checks_unavailable",
      "credentials_unavailable",
      "execution_environment_unavailable",
      "execution_not_started",
      "execution_timed_out",
      "profile_selection_timed_out",
      "execution_trace_invalid",
      "input_preparation_failed",
      "verification_unavailable",
      "verification_mismatch",
      "verification_expired",
      "run_stopped",
      "run_failed",
    ])
  };
  let summary_state = || string_enum(&["confirmed", "pending", "failed"]);
  schemas.insert(
    "IssuePrVerification".into(),
    object(
      [
        ("protected_checks_passed", boolean()),
        (
          "passed_public_targets",
          json!({"type":"array","items":{"type":"string"}}),
        ),
      ],
      &["protected_checks_passed", "passed_public_targets"],
    ),
  );
  schemas.insert(
    "IssuePrPublication".into(),
    object(
      [
        ("run_id", id()),
        ("verified_commit", revision()),
        ("verification", schema_ref("IssuePrVerification")),
        ("summary", summary_state()),
      ],
      &["run_id", "verified_commit", "summary"],
    ),
  );
  schemas.insert(
    "IssuePrContinuationRun".into(),
    object(
      [
        ("run_id", id()),
        ("state", schema_ref("FactoryRunState")),
        ("head", revision()),
        ("reasons", reasons()),
        ("verified_commit", revision()),
        ("result_pending", boolean()),
        ("verification", schema_ref("IssuePrVerification")),
        (
          "publication_failure",
          json!({"type":"string","enum":octacity_server_application::FactoryPublicationRejection::ALL}),
        ),
        ("failure", block()),
        ("failure_input", text()),
        ("summary", summary_state()),
      ],
      &["run_id", "state", "head", "reasons"],
    ),
  );
  schemas.insert("IssuePrContinuation".into(),object([
    ("state",string_enum(&["waiting_observation","waiting_checks","waiting_review","waiting_merge","queued","active","blocked","closed","merged","finished"])),
    ("reason",block()),
    ("reasons",reasons()),
    ("observed_at",non_negative_integer()),
    ("head",revision()),
    ("review",text()),
    ("checks",schema_ref("IssueExternalChecks")),
    ("origin_run_id",id()),
    ("latest_publication",schema_ref("IssuePrPublication")),
    ("runs",json!({"type":"array","maxItems":octacity_server_application::MAX_RECENT_PR_REWORK_RUNS,"items":schema_ref("IssuePrContinuationRun")})),
  ], &["state","reasons","runs"]));
  schemas.insert("IssueCodeReviewPage".into(),object([
    ("items",json!({"type":"array","maxItems":octacity_server_application::MAX_ISSUE_HISTORY_PAGE_SIZE,"items":schema_ref("IssueCodeReviewProjection")})),
    ("next_cursor",nullable(json!({"type":"string","minLength":1,"maxLength":octacity_server_application::MAX_ISSUE_OBSERVATION_CURSOR_BYTES}))),
    ("observation",string_enum(&["issue-code-review-membership-v1"]))
  ],&["items","next_cursor","observation"]));
  schemas.insert("RefreshIssueCodeReviewRequest".into(), object([], &[]));
  schemas.insert(
    "IssueCodeReviewObservationRecord".into(),
    object(
      [
        ("id", digest()),
        ("sequence", positive_integer()),
        ("association_id", digest()),
        ("observation", schema_ref("IssueCodeReviewObservation")),
      ],
      &["id", "sequence", "association_id", "observation"],
    ),
  );
  schemas.insert(
    "IssueCodeReviewObservationOutcome".into(),
    object(
      [
        ("disposition", schema_ref("MutationDisposition")),
        ("observation", schema_ref("IssueCodeReviewObservationRecord")),
      ],
      &["disposition", "observation"],
    ),
  );
  schemas.insert("IssueCodeReviewObservationPage".into(),object([
    ("association",schema_ref("IssueCodeReviewAssociation")),
    ("items",json!({"type":"array","maxItems":octacity_server_application::MAX_ISSUE_HISTORY_PAGE_SIZE,"items":schema_ref("IssueCodeReviewObservationRecord")})),
    ("availability",schema_ref("IssueCodeReviewAvailability")),
    ("next_cursor",nullable(json!({"type":"string","minLength":1,"maxLength":octacity_server_application::MAX_ISSUE_OBSERVATION_CURSOR_BYTES})))
  ],&["association","items","availability","next_cursor"]));
}
