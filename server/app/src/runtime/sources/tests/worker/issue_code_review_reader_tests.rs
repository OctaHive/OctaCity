//! Installed reader contracts through current managed grants and the common process host.
use super::*;
use crate::runtime::{HostedIssueCodeReviewObservations, IssueCodeReviewReadProfile};
use octacity_server_work_source::WorkAdapterRegistry;
use octacity_work_source_protocol::CredentialClass;

async fn installed() -> (
  Fixture,
  IssueCodeReviewReadProfile,
  IntegrationId,
  IssueCodeReviewSelection,
) {
  installed_with_purpose(IntegrationPurpose::RepositoryRead).await
}
async fn installed_with_purpose(
  purpose: IntegrationPurpose,
) -> (
  Fixture,
  IssueCodeReviewReadProfile,
  IntegrationId,
  IssueCodeReviewSelection,
) {
  let fixture = Fixture::enabled("merge-request-forge").await;
  let mut binding = fixture.profile.read.binding.clone();
  binding.capability = exact("review-reader", 71);
  let (access, id) = managed_access(&fixture, &binding, purpose).await;
  let mut resource = fixture.profile.read.resource.clone();
  resource.credential.class = CredentialClass::RepositoryRead;
  resource.credential.handle = "independent-repository-reader".into();
  let dir = fixture.root.path().join("merge-request-forge");
  let manifest = dir.join("adapter.toml");
  let mut content = std::fs::read_to_string(&manifest).unwrap();
  content.push_str(&format!("\n[protocol.review]\nmin=1\nmax=1\n[capabilities.review]\nchecks=true\ncancel=true\ncredential_class=\"vcs_read\"\nconfiguration_digest={:?}\n", "e".repeat(64)));
  std::fs::write(manifest, content).unwrap();
  std::fs::write(dir.join("review-mode.json"),serde_json::to_vec(&serde_json::json!({"facts":{
    "title":"Merge request title","number":"MR-42","url":null,"author":null,"state":"open","draft":null,"head":"original-head","base":null,"changed_files":null,"additions":0,"deletions":null,"review":null,"checks":null}})).unwrap()).unwrap();
  let selection = IssueCodeReviewSelection {
    source: binding.clone(),
    item: WorkSourceItem {
      resource: ExternalWorkIdentity::new("native-container").unwrap(),
      item: ExternalWorkIdentity::new("native-mr-42").unwrap(),
    },
  };
  let profile = IssueCodeReviewReadProfile {
    managed_access: access,
    project_id: fixture.input.project_id(),
    binding,
    repository: None,
    publication_targets: vec![],
    plugin: fixture.profile.read.plugin.clone(),
    provider_configuration: fixture.profile.read.provider_configuration,
    resource,
    network_hosts: fixture.profile.read.network_hosts.clone(),
    context: fixture.profile.read.context.clone(),
    page_items: 2,
    max_page_bytes: 65536,
  };
  (fixture, profile, id, selection)
}
fn reader(
  fixture: &Fixture,
  profile: IssueCodeReviewReadProfile,
  cancellation: CancellationToken,
) -> HostedIssueCodeReviewObservations {
  reader_with_clock(fixture, profile, cancellation, fixture.clock.clone())
}

fn reader_with_clock(
  fixture: &Fixture,
  profile: IssueCodeReviewReadProfile,
  cancellation: CancellationToken,
  clock: Arc<dyn FactoryExecutionClock>,
) -> HostedIssueCodeReviewObservations {
  HostedIssueCodeReviewObservations::new(
    Arc::new(WorkAdapterRegistry::discover(fixture.root.path()).unwrap()),
    vec![profile],
    clock,
    settings().operation_timeout,
    settings().cancellation_grace,
    cancellation,
  )
  .unwrap()
}

#[tokio::test]
async fn delivery_monitor_observes_authorized_feedback_and_stops_reading_when_closed() {
  use octacity_server_application::{CheckFailureMeaning, PrCheckIdentity};
  use std::num::NonZeroU16;

  struct AdvancingClock(AtomicI64);
  impl FactoryExecutionClock for AdvancingClock {
    fn now(&self) -> Result<Timestamp, ApplicationError> {
      Ok(time(self.0.fetch_add(1, Ordering::Relaxed)))
    }
  }

  let (fixture, profile, connection, selection) = installed().await;
  let directory = fixture.root.path().join("merge-request-forge");
  let manifest = directory.join("adapter.toml");
  let content = std::fs::read_to_string(&manifest)
    .unwrap()
    .replace("[protocol.review]\nmin=1\nmax=1", "[protocol.review]\nmin=2\nmax=2")
    .replace("[capabilities.review]", "[capabilities.review]\nworkflow_checks=true");
  std::fs::write(manifest, content).unwrap();
  let mode_path = directory.join("review-mode.json");
  let mut mode: serde_json::Value = serde_json::from_slice(&std::fs::read(&mode_path).unwrap()).unwrap();
  mode["facts"]["head"] = serde_json::json!("a".repeat(40));
  mode["review_pages"] = serde_json::json!({"":{"items":[{"id":"50","reviewer_id":"11","permission":"write",
    "state":"approved","submitted_at_micros":1,"body":null,"findings":[]}],"next_cursor":null}});
  mode["check_pages"] = serde_json::json!({"":{"checks":[],"coverage":{"page":1,"total_count":0}}});
  std::fs::write(&mode_path, serde_json::to_vec(&mode).unwrap()).unwrap();
  let context = &fixture.profile.read.context;
  let clock = Arc::new(AdvancingClock(AtomicI64::new(100)));
  let reader = reader_with_clock(&fixture, profile, CancellationToken::new(), clock.clone());
  let required = [(
    PrCheckIdentity {
      name: "test".parse().unwrap(),
      producer_id: "17".parse().unwrap(),
      workflow_id: "72".parse().unwrap(),
      event: "pull_request".parse().unwrap(),
    },
    CheckFailureMeaning::TestDefect,
  )]
  .into();
  let budget = NonZeroU16::new(2).unwrap();
  let reviewers = ["11".parse().unwrap(), "13".parse().unwrap()].into();
  let observed = reader
    .poll_delivery_review(
      context,
      fixture.input.project_id(),
      &selection,
      &required,
      &reviewers,
      budget,
    )
    .await
    .unwrap();
  assert!(observed.triggers.is_empty());
  let observed = observed.observation;
  assert_eq!(observed.review.as_ref().unwrap().as_str(), "approved");
  let checks = observed.check_details.as_ref().unwrap();
  assert!(!checks.has_more, "the reconciled policy is complete");
  assert_eq!(checks.items.len(), 1);
  assert_eq!(checks.items[0].name.as_str(), "test");
  assert_eq!(checks.items[0].state, IssueCheckState::Missing);

  assert_eq!(observed.head.as_ref().unwrap().as_str(), "a".repeat(40));
  let calls = directory.join("review-requests.jsonl");
  let log = std::fs::read_to_string(&calls).unwrap();
  let operations = log
    .lines()
    .map(|line| {
      serde_json::from_str::<serde_json::Value>(line).unwrap()["message"]["command"]["operation"]
        .as_str()
        .unwrap()
        .to_owned()
    })
    .collect::<Vec<_>>();
  assert_eq!(operations, ["observe", "reviews", "workflow_checks"]);

  mode["facts"]["draft"] = serde_json::json!(false);
  mode["review_pages"] = serde_json::json!({
    "":{"items":[
      {"id":"50","reviewer_id":"11","permission":"write","state":"changes_requested","submitted_at_micros":1,
       "body":"Preserve the stable ordering.",
       "findings":[{"id":"70","path":"src/lib.rs","line":12,"side":"right","body":"Keep this fallback."}]},
      {"id":"51","reviewer_id":"12","permission":"admin","state":"changes_requested","submitted_at_micros":2,
       "body":"An unconfigured reviewer must not supply remediation.","findings":[]}
    ],"next_cursor":"reviews-two"},
    "reviews-two":{"items":[
      {"id":"52","reviewer_id":"13","permission":"read","state":"changes_requested","submitted_at_micros":3,"body":null,"findings":[]}
    ],"next_cursor":null}
  });
  mode["check_pages"] = serde_json::json!({"":{"checks":[{
    "id":"90","name":"test","producer":"ci","producer_id":"17","attempt":{"suite_id":"27","started_at_micros":20,"completed_at_micros":30},
    "state":"completed","conclusion":"failure","url":null
  }],"coverage":{"page":1,"total_count":1}}});
  mode["job_pages"] = serde_json::json!({"27":{"":{
    "items":[{"id":900,"check":{"id":"90","name":"test","attempt":1}}],
    "run":{"id":72,"workflow_id":"72","event":"pull_request","review":"current","number":1},
    "coverage":{"page":1,"total_count":1},"next_cursor":null
  }}});
  std::fs::write(&mode_path, serde_json::to_vec(&mode).unwrap()).unwrap();
  let mixed = reader
    .poll_delivery_review(
      context,
      fixture.input.project_id(),
      &selection,
      &required,
      &reviewers,
      budget,
    )
    .await
    .unwrap();
  assert_eq!(mixed.observation.head.as_ref().unwrap().as_str(), "a".repeat(40));
  assert!(mixed.observation.check_details.as_ref().unwrap().observed_at < mixed.observation.observed_at);
  assert_eq!(
    mixed.triggers,
    [
      octacity_server_store::PrReworkTrigger::HumanReview { id: 50 },
      octacity_server_store::PrReworkTrigger::RequiredCheck {
        id: "90".parse().unwrap()
      },
    ]
  );
  assert_eq!(
    mixed.feedback[&mixed.triggers[0].digest()]
      .iter()
      .map(|text| text.as_str())
      .collect::<Vec<_>>(),
    [
      "Preserve the stable ordering.",
      "src/lib.rs:12 (candidate): Keep this fallback."
    ]
  );
  assert_eq!(
    mixed.feedback[&mixed.triggers[1].digest()][0].as_str(),
    "Required check failed: test"
  );
  assert_eq!(mixed.feedback.len(), 2);

  mode["review_pages"][""]["items"][0]["body"] = serde_json::json!("я".repeat(1_100));
  std::fs::write(&mode_path, serde_json::to_vec(&mode).unwrap()).unwrap();
  let long_review = reader
    .poll_delivery_review(
      context,
      fixture.input.project_id(),
      &selection,
      &required,
      &reviewers,
      budget,
    )
    .await
    .unwrap();
  let notes = &long_review.feedback[&mixed.triggers[0].digest()];
  assert_eq!(notes.len(), 2, "retain a bounded excerpt and the inline finding");
  assert!(notes[0].as_str().starts_with("яяя"));
  assert!(notes[0].as_str().ends_with("…"));

  mode["review_pages"][""]["items"][0]["body"] = serde_json::json!(format!("{} password=fixture", "я".repeat(1_100)));
  std::fs::write(&mode_path, serde_json::to_vec(&mode).unwrap()).unwrap();
  let sensitive_review = reader
    .poll_delivery_review(
      context,
      fixture.input.project_id(),
      &selection,
      &required,
      &reviewers,
      budget,
    )
    .await
    .unwrap();
  assert_eq!(sensitive_review.feedback[&mixed.triggers[0].digest()].len(), 1);

  let head = mixed.observation.head.as_ref().unwrap();
  mode["facts_after_workflow_jobs"] = serde_json::json!({"head": null});
  std::fs::write(&mode_path, serde_json::to_vec(&mode).unwrap()).unwrap();
  assert!(
    matches!(
      reader
        .poll_delivery_review(
          context,
          fixture.input.project_id(),
          &selection,
          &required,
          &reviewers,
          budget
        )
        .await,
      Err(crate::PrCheckReadError::Read(ApplicationError::SourceDependency {
        class: WorkSourceFailure::ProtocolFault,
        ..
      }))
    ),
    "an open PR without a head must be retried without treating its previous head as replaced"
  );

  let started_at = time(clock.0.load(Ordering::Relaxed));
  mode["facts_after_workflow_jobs"] = serde_json::json!({"head": "b".repeat(40)});
  std::fs::write(&mode_path, serde_json::to_vec(&mode).unwrap()).unwrap();
  let moved = reader
    .poll_delivery_review(
      context,
      fixture.input.project_id(),
      &selection,
      &required,
      &reviewers,
      budget,
    )
    .await
    .unwrap();
  assert_eq!(moved.observation.head.as_ref().unwrap().as_str(), "b".repeat(40));
  assert!(moved.observation.observed_at > started_at);
  assert!(moved.observation.check_details.is_none());
  assert!(moved.triggers.is_empty());
  let earlier = moved.earlier.unwrap();
  assert_eq!(earlier.head.as_ref(), Some(head));
  assert_eq!(earlier.observed_at, started_at);
  let checks = earlier.check_details.unwrap();
  assert_eq!(&checks.head, head);
  assert_eq!(checks.observed_at, started_at);
  assert_eq!(checks.items[0].state, IssueCheckState::Fail);
  mode.as_object_mut().unwrap().remove("facts_after_workflow_jobs");

  mode["draft_after_review_read"] = serde_json::json!(true);
  std::fs::write(&mode_path, serde_json::to_vec(&mode).unwrap()).unwrap();
  let drafted = reader
    .poll_delivery_review(
      context,
      fixture.input.project_id(),
      &selection,
      &required,
      &reviewers,
      budget,
    )
    .await
    .unwrap();
  assert_eq!(drafted.observation.head.as_ref(), Some(head));
  assert_eq!(drafted.observation.draft, Some(true));
  assert!(drafted.triggers.is_empty());
  mode.as_object_mut().unwrap().remove("draft_after_review_read");

  mode["check_pages"][""]["checks"][0]["conclusion"] = serde_json::json!("success");
  std::fs::write(&mode_path, serde_json::to_vec(&mode).unwrap()).unwrap();
  let passed = reader
    .poll_delivery_review(
      context,
      fixture.input.project_id(),
      &selection,
      &required,
      &reviewers,
      budget,
    )
    .await
    .unwrap();
  assert_eq!(passed.observation.head.as_ref(), Some(head));
  assert_eq!(passed.triggers, mixed.triggers[..1]);

  mode["review_pages"][""]["items"][0]["state"] = serde_json::json!("dismissed");
  mode["review_pages"][""]["items"][0]["body"] = serde_json::Value::Null;
  mode["review_pages"][""]["items"][0]["findings"] = serde_json::json!([]);
  std::fs::write(&mode_path, serde_json::to_vec(&mode).unwrap()).unwrap();
  let dismissed = reader
    .poll_delivery_review(
      context,
      fixture.input.project_id(),
      &selection,
      &required,
      &reviewers,
      budget,
    )
    .await
    .unwrap();
  assert_eq!(dismissed.observation.head.as_ref(), Some(head));
  assert!(dismissed.triggers.is_empty());
  assert!(dismissed.feedback.is_empty());

  mode["facts"]["state"] = serde_json::json!("closed");
  mode["facts"]["head"] = serde_json::Value::Null;
  std::fs::write(&mode_path, serde_json::to_vec(&mode).unwrap()).unwrap();
  std::fs::remove_file(&calls).unwrap();
  let closed = reader
    .poll_delivery_review(
      context,
      fixture.input.project_id(),
      &selection,
      &required,
      &reviewers,
      budget,
    )
    .await
    .unwrap();
  assert_eq!(closed.observation.state, Some(IssueCodeReviewState::Closed));
  assert!(closed.triggers.is_empty());
  let prior = std::fs::read_to_string(&calls).unwrap();
  assert_eq!(prior.lines().count(), 1);
  fixture
    .store
    .publish_integration_project_access(octacity_server_store::testing::management_mutation(
      PublishIntegrationProjectAccess {
        intent: IntegrationProjectAccessIntent {
          connection_id: connection,
          connection_version: IntegrationVersion::INITIAL,
          project_id: fixture.input.project_id(),
          expected_current_version: Some(IntegrationVersion::INITIAL),
          resources: vec![],
        },
        idempotency_key: "revoke-monitor-grant".parse().unwrap(),
        published_at: time(101),
      },
    ))
    .await
    .unwrap();
  assert!(matches!(
    reader
      .poll_delivery_review(
        context,
        fixture.input.project_id(),
        &selection,
        &required,
        &reviewers,
        budget
      )
      .await,
    Err(crate::PrCheckReadError::Read(ApplicationError::CapabilityUnavailable))
  ));
  assert_eq!(std::fs::read_to_string(&calls).unwrap(), prior);
  assert!(fixture.runs().await.is_empty());
}

#[tokio::test]
async fn installed_review_reader_requires_current_independent_repository_grants() {
  let (fixture, profile, id, selection) = installed().await;
  let context = &fixture.profile.read.context;
  let project = fixture.input.project_id();
  let reader = reader(&fixture, profile, CancellationToken::new());
  reader.authorize(context, project, &selection).await.unwrap();
  let calls = fixture.root.path().join("merge-request-forge/review-requests.jsonl");
  assert!(!calls.exists(), "authorization and visibility do not spawn processes");
  let observed = reader.read(context, project, &selection).await.unwrap();
  assert_eq!(observed.selection, selection);
  assert_eq!(observed.title.unwrap().as_str(), "Merge request title");
  assert_eq!(observed.number.unwrap().as_str(), "MR-42");
  assert_eq!(observed.observed_at, time(100));
  assert_eq!(observed.head.unwrap().as_str(), "original-head");
  assert_eq!(observed.additions, Some(0));
  assert!(observed.changed_files.is_none() && observed.draft.is_none() && observed.checks.is_none());
  let before = std::fs::read(&calls).unwrap();
  fixture
    .store
    .publish_integration_project_access(octacity_server_store::testing::management_mutation(
      PublishIntegrationProjectAccess {
        intent: IntegrationProjectAccessIntent {
          connection_id: id,
          connection_version: IntegrationVersion::INITIAL,
          project_id: project,
          expected_current_version: Some(IntegrationVersion::INITIAL),
          resources: vec![],
        },
        idempotency_key: IdempotencyKey::new("revoke-review-read").unwrap(),
        published_at: time(110),
      },
    ))
    .await
    .unwrap();
  assert!(reader.read(context, project, &selection).await.is_err());
  assert_eq!(
    std::fs::read(&calls).unwrap(),
    before,
    "revocation precedes provider and credential IO"
  );
  assert!(
    reader
      .visibility(context, project)
      .await
      .unwrap()
      .allows(&selection.repository_identity()),
    "protected grant revocation preserves installed metadata visibility"
  );
  assert!(fixture.runs().await.is_empty());
  assert!(fixture.bytes.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn installed_check_reads_keep_original_head_and_return_one_page_with_retry_advice() {
  let (fixture, profile, _, selection) = installed().await;
  let directory = fixture.root.path().join("merge-request-forge");
  std::fs::write(directory.join("review-mode.json"),serde_json::to_vec(&serde_json::json!({"checks":[{
    "id":"pipeline-17","name":"Second vocabulary","producer":null,"state":"unknown","conclusion":null,"url":null}],"next_cursor":"next-page"})).unwrap()).unwrap();
  let reader = reader(&fixture, profile, CancellationToken::new());
  let request = crate::runtime::ReadIssueCodeReviewChecks {
    project_id: fixture.input.project_id(),
    selection,
    head: ImmutableRevision::new("original-head").unwrap(),
    read_id: FactoryDigest::from_bytes([81; 32]),
    continuation: None,
    limit: 50,
  };
  let page = reader
    .read_checks(&fixture.profile.read.context, request.clone())
    .await
    .unwrap();
  assert_eq!(page.head, "original-head");
  assert_eq!(page.items[0].name, "Second vocabulary");
  assert!(page.items[0].conclusion.is_none());
  assert_eq!(page.next_cursor.as_deref(), Some("next-page"));
  let calls = directory.join("review-requests.jsonl");
  let captured: serde_json::Value = serde_json::from_str(std::fs::read_to_string(&calls).unwrap().trim()).unwrap();
  assert_eq!(captured["message"]["command"]["payload"]["max_items"], 2);
  assert_eq!(captured["message"]["command"]["payload"]["read_id"], "51".repeat(32));
  std::fs::write(
    directory.join("review-mode.json"),
    br#"{"failure":{"class":"transient","retry_after_millis":2000}}"#,
  )
  .unwrap();
  assert!(matches!(
    reader.read_checks(&fixture.profile.read.context, request).await,
    Err(ApplicationError::SourceDependency {
      class: WorkSourceFailure::RateLimited,
      retry_after_millis: Some(2000)
    })
  ));
  assert_eq!(
    std::fs::read_to_string(&calls).unwrap().lines().count(),
    2,
    "each explicit read makes one bounded attempt; retry hints do not trigger hidden retries or paging"
  );
}

#[tokio::test]
async fn rework_check_read_reconciles_verified_v2_pages_within_the_pass_budget() {
  use crate::{PrCheckReadError, ReadIssueCodeReviewChecks};
  use octacity_server_application::{CheckFailureMeaning, PrCheckIdentity, PrCheckStatus};
  use std::num::NonZeroU16;

  let (fixture, profile, _, selection) = installed().await;
  let directory = fixture.root.path().join("merge-request-forge");
  let manifest = directory.join("adapter.toml");
  let content = std::fs::read_to_string(&manifest)
    .unwrap()
    .replace("[protocol.review]\nmin=1\nmax=1", "[protocol.review]\nmin=1\nmax=2")
    .replace("[capabilities.review]", "[capabilities.review]\nworkflow_checks=true");
  std::fs::write(manifest, content).unwrap();
  let check = |id, name, conclusion, (start, end)| {
    serde_json::json!({
      "id":id, "name":name, "producer":"ci", "producer_id":"17",
      "attempt":{"suite_id":"27","started_at_micros":start,"completed_at_micros":end},
      "state":"completed", "conclusion":conclusion, "url":null
    })
  };
  let job =
    |id, check_id, name, attempt| serde_json::json!({"id":id,"check":{"id":check_id,"name":name,"attempt":attempt}});
  let run = serde_json::json!({"id":72,"workflow_id":"72","event":"pull_request","review":"current","number":1});
  let mode = serde_json::json!({
    "check_pages":{
      "":{"checks":[check("90","test","failure",(31,40)),check("30","lint","failure",(10,20))],
          "coverage":{"page":1,"total_count":3},"next_cursor":"opaque-next"},
      "opaque-next":{"checks":[check("3","test","success",(21,30))],
                     "coverage":{"page":2,"total_count":3}}
    },
    "job_pages":{"27":{"":{
      "items":[job(900,"90","test",1),job(901,"3","test",2)], "run":run,
      "coverage":{"page":1,"total_count":2},"next_cursor":null
    }}}
  });
  std::fs::write(directory.join("review-mode.json"), serde_json::to_vec(&mode).unwrap()).unwrap();

  let reader = reader(&fixture, profile, CancellationToken::new());
  let context = &fixture.profile.read.context;
  let request = ReadIssueCodeReviewChecks {
    project_id: fixture.input.project_id(),
    selection,
    head: ImmutableRevision::new("a".repeat(40)).unwrap(),
    read_id: FactoryDigest::from_bytes([82; 32]),
    continuation: None,
    limit: 50,
  };
  let identity = PrCheckIdentity {
    name: "test".parse().unwrap(),
    producer_id: "17".parse().unwrap(),
    workflow_id: "72".parse().unwrap(),
    event: "pull_request".parse().unwrap(),
  };
  let policy = [(identity.clone(), CheckFailureMeaning::TestDefect)].into();
  assert!(matches!(
    reader
      .read_rework_checks(context, request.clone(), &policy, NonZeroU16::new(1).unwrap())
      .await,
    Err(PrCheckReadError::PageBudgetExhausted)
  ));
  let result = reader
    .read_rework_checks(context, request.clone(), &policy, NonZeroU16::new(2).unwrap())
    .await
    .unwrap();
  assert_eq!(result.required[&identity].status, PrCheckStatus::Passed);
  assert_eq!(result.required[&identity].attempt_id.as_ref().unwrap().as_str(), "3");
  assert_eq!(result.subject.item_id, "native-mr-42");
  assert_eq!(result.head, "a".repeat(40));
  let log = std::fs::read_to_string(directory.join("review-requests.jsonl")).unwrap();
  let requests: Vec<serde_json::Value> = log.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
  assert_eq!(requests.len(), 4);
  for request in &requests[..3] {
    assert_eq!(request["message"]["protocol_version"], 2);
    assert_eq!(request["message"]["command"]["operation"], "workflow_checks");
    assert_eq!(request["message"]["command"]["payload"]["read_id"], "52".repeat(32));
    assert_eq!(request["message"]["command"]["payload"]["max_items"], 2);
  }
  assert_eq!(requests[2]["message"]["command"]["payload"]["cursor"], "opaque-next");
  let jobs = &requests[3]["message"]["command"];
  assert_eq!(jobs["operation"], "workflow_jobs");
  assert_eq!(jobs["payload"]["suite_id"], "27");
  assert_eq!(jobs["payload"]["read"]["read_id"], "52".repeat(32));
  assert!(jobs["payload"]["read"]["cursor"].is_null());

  let mode_path = directory.join("review-mode.json");
  let calls = directory.join("review-requests.jsonl");
  for (second_total, first_id, next_cursor) in
    [(6, "3", "third-page"), (5, "90", "third-page"), (5, "3", "opaque-next")]
  {
    let mut invalid = mode.clone();
    invalid["check_pages"][""]["coverage"]["total_count"] = serde_json::json!(5);
    invalid["check_pages"]["opaque-next"] = serde_json::json!({
      "checks":[check(first_id,"test","success",(21,30)),check("4","lint","success",(21,30))],
      "coverage":{"page":2,"total_count":second_total},"next_cursor":next_cursor
    });
    std::fs::write(&mode_path, serde_json::to_vec(&invalid).unwrap()).unwrap();
    std::fs::remove_file(&calls).unwrap();
    let error = reader
      .read_rework_checks(context, request.clone(), &policy, NonZeroU16::new(3).unwrap())
      .await
      .unwrap_err();
    assert!(
      matches!(
        error,
        PrCheckReadError::Coverage(crate::PrCheckCoverageError::Incomplete)
      ),
      "{error:?}"
    );
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 2);
  }

  let mut retry_between_reads = mode.clone();
  retry_between_reads["check_pages"] = serde_json::json!({
    "":{"checks":[check("90","test","failure",(31,40))],
        "coverage":{"page":1,"total_count":1}}
  });
  let mut newer_run = retry_between_reads.clone();
  let mut lint = check("30", "lint", "success", (41, 50));
  lint["attempt"]["suite_id"] = serde_json::json!("28");
  newer_run["check_pages"][""]["checks"]
    .as_array_mut()
    .unwrap()
    .push(lint);
  newer_run["check_pages"][""]["coverage"]["total_count"] = serde_json::json!(2);
  newer_run["job_pages"]["27"][""]["items"] = serde_json::json!([job(900, "90", "test", 1)]);
  newer_run["job_pages"]["27"][""]["coverage"]["total_count"] = serde_json::json!(1);
  newer_run["job_pages"]["28"] = serde_json::json!({"":{
    "items":[{"id":902,"check":null}],
    "run":{"id":73,"workflow_id":"72","event":"pull_request","review":"current","number":2},
    "coverage":{"page":1,"total_count":1},"next_cursor":null
  }});
  let mut historical_job = mode.clone();
  historical_job["check_pages"] = serde_json::json!({
    "":{"checks":[check("3","test","success",(21,30))],
        "coverage":{"page":1,"total_count":1}}
  });
  let mut partial_retry = retry_between_reads.clone();
  partial_retry["job_pages"]["27"][""]["items"][1]["check"]["name"] = serde_json::json!("lint");
  let mut other_pr = newer_run.clone();
  other_pr["job_pages"]["28"][""]["run"]["review"] = serde_json::json!("other");
  let mut unordered_job = mode.clone();
  unordered_job["job_pages"]["27"][""]["items"][1]["check"]
    .as_object_mut()
    .unwrap()
    .remove("attempt");
  let mut unordered_job_between_reads = unordered_job.clone();
  unordered_job_between_reads["check_pages"] = retry_between_reads["check_pages"].clone();
  let mut unordered_other_job = unordered_job_between_reads.clone();
  unordered_other_job["job_pages"]["27"][""]["items"][1]["check"]["name"] = serde_json::json!("lint");

  use PrCheckStatus::{Indeterminate, Missing, Passed, TestDefect};
  for (case, changed, expected) in [
    ("retry between reads", &retry_between_reads, (Indeterminate, None)),
    ("newer run without the required job", &newer_run, (Missing, None)),
    ("historical job", &historical_job, (Passed, Some("3"))),
    ("partial retry", &partial_retry, (TestDefect, Some("90"))),
    ("different PR", &other_pr, (TestDefect, Some("90"))),
    ("required job with unknown order", &unordered_job, (Indeterminate, None)),
    (
      "required job with unknown order absent from Checks",
      &unordered_job_between_reads,
      (Indeterminate, None),
    ),
    ("optional unordered job", &unordered_other_job, (TestDefect, Some("90"))),
  ] {
    std::fs::write(&mode_path, serde_json::to_vec(changed).unwrap()).unwrap();
    let result = reader
      .read_rework_checks(context, request.clone(), &policy, NonZeroU16::new(2).unwrap())
      .await
      .unwrap_or_else(|error| panic!("{case}: {error:?}"));
    let check = &result.required[&identity];
    assert_eq!(
      (check.status, check.attempt_id.as_ref().map(|id| id.as_str())),
      expected,
      "{case}"
    );
  }

  let mut cross_suite = newer_run;
  cross_suite["check_pages"][""]["checks"][1]["name"] = serde_json::json!("test");
  cross_suite["job_pages"]["27"][""]["items"] = serde_json::json!([job(900, "90", "test", 1), {"id":902,"check":null}]);
  cross_suite["job_pages"]["27"][""]["coverage"]["total_count"] = serde_json::json!(2);
  let latest_jobs = &mut cross_suite["job_pages"]["28"];
  let latest_run = latest_jobs[""]["run"].clone();
  *latest_jobs = serde_json::json!({
    "":{"items":[job(901,"30","test",1), {"id":903,"check":null}], "run":latest_run,
        "coverage":{"page":1,"total_count":3},"next_cursor":"more-jobs"},
    "more-jobs":{"items":[{"id":904,"check":null}], "run":latest_run,
                 "coverage":{"page":2,"total_count":3},"next_cursor":null}
  });
  std::fs::write(&mode_path, serde_json::to_vec(&cross_suite).unwrap()).unwrap();
  let result = reader
    .read_rework_checks(context, request.clone(), &policy, NonZeroU16::new(2).unwrap())
    .await
    .unwrap();
  assert_eq!(result.required[&identity].status, Passed);
  assert_eq!(result.required[&identity].attempt_id.as_ref().unwrap().as_str(), "30");

  let mut duplicate_job_with_check = cross_suite.clone();
  duplicate_job_with_check["job_pages"]["28"][""]["items"][0]["id"] = serde_json::json!(900);
  let mut duplicate_job_without_check = cross_suite.clone();
  duplicate_job_without_check["job_pages"]["28"][""]["items"][1]["id"] = serde_json::json!(902);
  let mut duplicate_check_link = cross_suite;
  let check_link = serde_json::json!({"id":"31","name":"lint","attempt":1});
  duplicate_check_link["job_pages"]["27"][""]["items"][1]["check"] = check_link.clone();
  duplicate_check_link["job_pages"]["28"][""]["items"][1]["check"] = check_link;
  for (case, invalid) in [
    ("duplicate job ID with a check", duplicate_job_with_check),
    ("duplicate job ID without a check", duplicate_job_without_check),
    ("duplicate linked check ID with distinct job IDs", duplicate_check_link),
  ] {
    std::fs::write(&mode_path, serde_json::to_vec(&invalid).unwrap()).unwrap();
    std::fs::remove_file(&calls).unwrap();
    let result = reader
      .read_rework_checks(context, request.clone(), &policy, NonZeroU16::new(2).unwrap())
      .await;
    assert!(
      matches!(
        result,
        Err(PrCheckReadError::Coverage(crate::PrCheckCoverageError::Incomplete))
      ),
      "{case}: {result:?}"
    );
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 3, "{case}");
  }

  let mut misnamed = mode.clone();
  misnamed["job_pages"]["27"][""]["items"][0]["check"]["name"] = serde_json::json!("lint");
  std::fs::write(&mode_path, serde_json::to_vec(&misnamed).unwrap()).unwrap();
  let result = reader
    .read_rework_checks(context, request.clone(), &policy, NonZeroU16::new(2).unwrap())
    .await
    .unwrap();
  assert_eq!(result.required[&identity].status, PrCheckStatus::Indeterminate);
  assert!(result.required[&identity].attempt_id.is_none());

  let mut paged = mode.clone();
  let unrelated = serde_json::json!({"id":902,"check":null});
  paged["job_pages"]["27"] = serde_json::json!({
    "":{"items":[job(900,"90","test",1), unrelated], "run":run,
        "coverage":{"page":1,"total_count":4},"next_cursor":"more-jobs"},
    "more-jobs":{"items":[job(901,"3","test",2), {"id":903,"check":null}], "run":run,
                 "coverage":{"page":2,"total_count":4},"next_cursor":null}
  });
  std::fs::write(&mode_path, serde_json::to_vec(&paged).unwrap()).unwrap();
  std::fs::remove_file(&calls).unwrap();
  let result = reader
    .read_rework_checks(context, request.clone(), &policy, NonZeroU16::new(2).unwrap())
    .await
    .unwrap();
  assert_eq!(result.required[&identity].status, PrCheckStatus::Passed);
  let log = std::fs::read_to_string(&calls).unwrap();
  let requests: Vec<serde_json::Value> = log.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
  assert_eq!(requests.len(), 4);
  assert_eq!(
    requests[3]["message"]["command"]["payload"]["read"]["cursor"],
    "more-jobs"
  );

  let mut duplicate = paged.clone();
  duplicate["job_pages"]["27"]["more-jobs"]["items"][1] = unrelated;
  let mut duplicate_check = paged.clone();
  duplicate_check["job_pages"]["27"]["more-jobs"]["items"][1]["check"] =
    paged["job_pages"]["27"][""]["items"][0]["check"].clone();
  let mut changed_run = paged;
  changed_run["job_pages"]["27"]["more-jobs"]["run"]["id"] = serde_json::json!(73);
  for invalid in [duplicate, duplicate_check, changed_run] {
    std::fs::write(&mode_path, serde_json::to_vec(&invalid).unwrap()).unwrap();
    let error = reader
      .read_rework_checks(context, request.clone(), &policy, NonZeroU16::new(2).unwrap())
      .await
      .unwrap_err();
    assert!(
      matches!(
        error,
        PrCheckReadError::Coverage(crate::PrCheckCoverageError::Incomplete)
      ),
      "{error:?}"
    );
  }
  std::fs::write(
    directory.join("review-mode.json"),
    br#"{"failure":{"class":"transient","retry_after_millis":2000}}"#,
  )
  .unwrap();
  assert!(matches!(
    reader
      .read_rework_checks(context, request, &policy, NonZeroU16::new(2).unwrap())
      .await,
    Err(PrCheckReadError::Read(ApplicationError::SourceDependency {
      class: WorkSourceFailure::RateLimited,
      retry_after_millis: Some(2000)
    }))
  ));
  assert!(fixture.runs().await.is_empty());
}

#[tokio::test]
async fn lineage_requires_an_explicit_local_repository_and_exact_publication_policy_mapping() {
  let (fixture, mut profile, _, selection) = installed().await;
  let repository = RepositoryId::generate();
  let target = exact("original-publication-policy", 82);
  let candidate = CandidateSubject::new(
    ExactSubject::new(
      fixture.input.project_id(),
      repository,
      ImmutableRevision::new("base").unwrap(),
    ),
    ImmutableRevision::new("head").unwrap(),
    FactoryDigest::from_bytes([83; 32]),
  );
  let context = &fixture.profile.read.context;
  let unavailable = reader(&fixture, profile.clone(), CancellationToken::new());
  assert!(
    unavailable
      .authorize_candidate(context, &selection, &candidate)
      .await
      .is_err()
  );
  profile.repository = Some(repository);
  profile.publication_targets = vec![target.clone()];
  let installed = reader(&fixture, profile, CancellationToken::new());
  installed
    .authorize_candidate(context, &selection, &candidate)
    .await
    .unwrap();
  installed
    .authorize_publication(context, fixture.input.project_id(), &selection, &target)
    .await
    .unwrap();
  assert!(
    installed
      .authorize_publication(
        context,
        fixture.input.project_id(),
        &selection,
        &exact("another-mirror", 84)
      )
      .await
      .is_err()
  );
  let wrong = CandidateSubject::new(
    ExactSubject::new(
      fixture.input.project_id(),
      RepositoryId::generate(),
      ImmutableRevision::new("base").unwrap(),
    ),
    ImmutableRevision::new("head").unwrap(),
    FactoryDigest::from_bytes([83; 32]),
  );
  assert!(
    installed
      .authorize_candidate(context, &selection, &wrong)
      .await
      .is_err()
  );
  assert!(
    !fixture
      .root
      .path()
      .join("merge-request-forge/review-requests.jsonl")
      .exists(),
    "mapping verification never spawns a provider or resolves credentials"
  );
}

#[tokio::test]
async fn ticket_or_delivery_grants_cannot_authorize_repository_observations() {
  for purpose in [
    IntegrationPurpose::TaskRead,
    IntegrationPurpose::TaskUpdate,
    IntegrationPurpose::Delivery,
  ] {
    let (fixture, profile, _, selection) = installed_with_purpose(purpose).await;
    let reader = reader(&fixture, profile, CancellationToken::new());
    assert!(
      reader
        .read(&fixture.profile.read.context, fixture.input.project_id(), &selection)
        .await
        .is_err()
    );
    assert!(
      !fixture
        .root
        .path()
        .join("merge-request-forge/review-requests.jsonl")
        .exists()
    );
  }
}

#[tokio::test]
async fn review_read_supervision_keeps_original_time_and_discards_revoked_or_cancelled_responses() {
  for outcome in ["observed", "revoked", "cancelled", "timeout"] {
    let (fixture, profile, id, selection) = installed().await;
    let mode = fixture.root.path().join("merge-request-forge/review-mode.json");
    let mut value: serde_json::Value = serde_json::from_slice(&std::fs::read(&mode).unwrap()).unwrap();
    value["pause"] = serde_json::json!(true);
    std::fs::write(mode, serde_json::to_vec(&value).unwrap()).unwrap();
    let cancellation = CancellationToken::new();
    let reader = Arc::new(
      HostedIssueCodeReviewObservations::new(
        Arc::new(WorkAdapterRegistry::discover(fixture.root.path()).unwrap()),
        vec![profile],
        fixture.clock.clone(),
        if outcome == "timeout" {
          Duration::from_secs(1)
        } else {
          settings().operation_timeout
        },
        settings().cancellation_grace,
        cancellation.clone(),
      )
      .unwrap(),
    );
    let task = tokio::spawn({
      let context = fixture.profile.read.context.clone();
      let reader = reader.clone();
      let project = fixture.input.project_id();
      async move { reader.read(&context, project, &selection).await }
    });
    if outcome != "timeout" {
      fixture.wait_for_provider_file("review-reading").await;
      fixture.clock.0.store(200, Ordering::SeqCst);
    }
    if outcome == "revoked" {
      fixture
        .store
        .publish_integration_project_access(octacity_server_store::testing::management_mutation(
          PublishIntegrationProjectAccess {
            intent: IntegrationProjectAccessIntent {
              connection_id: id,
              connection_version: IntegrationVersion::INITIAL,
              project_id: fixture.input.project_id(),
              expected_current_version: Some(IntegrationVersion::INITIAL),
              resources: vec![],
            },
            idempotency_key: IdempotencyKey::new("revoke-in-flight-review").unwrap(),
            published_at: time(110),
          },
        ))
        .await
        .unwrap();
    }
    if outcome == "cancelled" {
      cancellation.cancel();
    } else if outcome != "timeout" {
      fixture.release_provider();
    }
    let result = tokio::time::timeout(TEST_WAIT, task).await.unwrap().unwrap();
    match outcome {
      "observed" => assert_eq!(result.unwrap().observed_at, time(100)),
      "cancelled" => assert!(matches!(
        result,
        Err(ApplicationError::SourceDependency {
          class: WorkSourceFailure::Cancelled,
          ..
        })
      )),
      "timeout" => assert!(matches!(
        result,
        Err(ApplicationError::SourceDependency {
          class: WorkSourceFailure::Timeout,
          ..
        })
      )),
      _ => assert!(result.is_err()),
    }
    assert!(fixture.runs().await.is_empty());
  }
}

#[tokio::test]
async fn installed_review_observation_retains_bounded_external_checks_for_its_original_head() {
  let (fixture, profile, _, selection) = installed().await;
  let directory = fixture.root.path().join("merge-request-forge");
  let path = directory.join("review-mode.json");
  let mut mode: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
  mode["checks"] = serde_json::json!([
    {"id":"ci-1","name":"contract","producer":"native-ci","state":"completed","conclusion":"skipped","url":"https://provider.example/private-thumbnail"},
    {"id":"ci-2","name":"audit","producer":null,"state":"unknown","conclusion":null,"url":null}
  ]);
  mode["next_cursor"] = serde_json::json!("opaque-next");
  std::fs::write(path, serde_json::to_vec(&mode).unwrap()).unwrap();
  let reader = reader(&fixture, profile, CancellationToken::new());
  let observation = reader
    .read(&fixture.profile.read.context, fixture.input.project_id(), &selection)
    .await
    .unwrap();
  let checks = observation
    .check_details
    .as_ref()
    .expect("explicit review observation retains typed CI through the existing reader");
  assert_eq!(checks.head.as_str(), "original-head");
  assert_eq!(checks.observed_at, observation.observed_at);
  assert_eq!(checks.items[0].state, IssueCheckState::Skipped);
  assert_eq!(checks.items[1].state, IssueCheckState::Indeterminate);
  assert!(
    checks.has_more,
    "a partial provider page cannot establish complete checks or acceptance"
  );
  assert!(!serde_json::to_string(&checks).unwrap().contains("private-thumbnail"));
  let calls = std::fs::read_to_string(directory.join("review-requests.jsonl")).unwrap();
  assert_eq!(
    calls.lines().count(),
    2,
    "one metadata and one bounded original-head check observation"
  );
}
