//! Released Delivery qualification with disposable PostgreSQL and a local review branch.
use super::*;
use crate::requirements_contract::ticket_delivery::delivery_admission_choices;
#[path = "pr_rework_execution.rs"]
mod execution_fixture;
#[path = "../support/issue_review_reader.rs"]
mod issue_review_reader;
use execution_fixture::{delivery_qualification_owner, delivery_v15_qualification_fixture, qualification_owner};
use serde_json::json;
use std::{
  io::Write,
  process::{Command, Stdio},
  sync::atomic::{AtomicBool, Ordering},
};

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service and local Git"]
async fn pr_rework_admission_checks_coder_checkout_and_preserves_independent_pins() {
  for checkout in [
    CheckoutFixture::ExactCoder,
    CheckoutFixture::ExactCoderWithoutCapture,
    CheckoutFixture::IndependentPin,
    CheckoutFixture::MovingWithoutCapture,
    CheckoutFixture::RenamedReworkOutcome,
    CheckoutFixture::CompatibleCoderSchema,
  ] {
    let database = postgres_support::TestDatabase::migrated().await;
    let git = Arc::new(LocalReview::new());
    let base = git.commit(None, "original base");
    let head = git.commit(Some(&base), "current PR head");
    git.git(&["update-ref", "refs/heads/main", base.as_str()], "");
    let (original, _) = delivery_v15_qualification_fixture(base.clone(), |_| unreachable!());
    let (original, repository) = with_code_source(original, checkout);
    let policies = octacity_server_store::testing::factory_project_policies_with_access(
      original.work.configuration().project_id(),
      true,
      true,
      original.flow.limits().permissions().clone(),
    );
    let (store, original) =
      admission_request_with(&database.pool, &original, Some(repository), Some(&policies), |base| {
        delivery_admission_choices(&original, base.entries())
      })
      .await;
    let work = original.work;
    let repository = work.subject().repository().unwrap();
    let request = FactoryWorkAdmissionIntent {
      project_id: repository.project_id(),
      configuration_id: work.configuration().id(),
      configuration_version: work.configuration().version(),
      repository_id: Some(repository.repository_id()),
      repository_version: original.repository_version,
      external_identity: "rework".parse().unwrap(),
      source: RepositorySourceSelection::ExactRevision(head.clone()).into(),
      artifacts: work.artifacts().clone(),
      classification: WorkClassification::new(work.priority(), work.risk(), work.metadata().clone()),
      profile_overrides: work.profile_overrides().clone(),
      idempotency_key: "rework-test".parse().unwrap(),
      admitted_at: at(1),
    };
    let probe = FactoryAdmissionProbe {
      source_scope: FactoryWorkSourceScope {
        source: octacity_server_store::PR_REWORK_SOURCE.parse().unwrap(),
        security_scope: scope(),
      },
      intent_digest: FactoryDigest::from_bytes([42; 32]),
      external_identity: request.external_identity.clone(),
      idempotency_key: request.idempotency_key.clone(),
    };
    let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
    let result = FactoryAdmissionHandlers::new(store.clone(), git)
      .with_repositories(store)
      .prepare_pr_rework(&context, request, probe, work.configuration(), Default::default())
      .await;
    if matches!(
      checkout,
      CheckoutFixture::ExactCoder | CheckoutFixture::ExactCoderWithoutCapture
    ) {
      let Err(ApplicationError::FactoryValidation(report)) = result else {
        panic!("a Coder checkout explicitly pinned to the original base must be rejected before admission");
      };
      assert_eq!(report.errors[0].code, "pr_rework_checkout_mismatch");
    } else {
      let accepted = result.expect("an independent read-only pin must not prevent rework");
      let revision = |name| {
        accepted
          .flow
          .code_pins()
          .iter()
          .find(|pin| pin.source == key(name))
          .unwrap()
          .subject
          .base_revision()
      };
      assert_eq!(revision("code"), &head);
      if checkout == CheckoutFixture::IndependentPin {
        assert_eq!(revision("independent"), &base);
      }
    }
    database.cleanup().await;
  }
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service and local Git"]
async fn released_delivery_qualifies_pr_rework() {
  use octacity_server_store_postgres::{MIGRATOR, migrate, run_migrator};
  let database = postgres_support::TestDatabase::empty().await;
  let before_publication_index = sqlx::migrate::Migrator::with_migrations(
    MIGRATOR
      .iter()
      // Keep the legacy publication projection while running the current write guard and phase pools.
      .filter(|migration| migration.version < 157 || matches!(migration.version, 169 | 171..=174))
      .cloned()
      .collect(),
  );
  run_migrator(&database.pool, &before_publication_index).await.unwrap();
  let git = Arc::new(LocalReview::new());
  let base = git.commit(None, "original base");
  let (admission, execution) = delivery_v15_qualification_fixture(base.clone(), {
    let git = git.clone();
    move |request| {
      let head = request.causality.context.checkout_revision().unwrap();
      git.commit(Some(head), &format!("Coder change from {head}"))
    }
  });
  git.git(&["update-ref", "refs/heads/main", base.as_str()], "");
  let (admission, repository) = with_code_source(admission, CheckoutFixture::MovingWithoutCapture);
  let project = admission.work.configuration().project_id();
  let policies = octacity_server_store::testing::factory_project_policies_with_access(
    project,
    true,
    true,
    admission.flow.limits().permissions().clone(),
  );
  let (store, request) =
    admission_request_with(&database.pool, &admission, Some(repository), Some(&policies), |base| {
      delivery_admission_choices(&admission, base.entries())
    })
    .await;
  let issue = store
    .create_issue(mutation(CreateIssue {
      assignees: Default::default(),
      id: IssueId::generate(),
      intent: CreateIssueIntent {
        project_id: project,
        planning: Default::default(),
        content: IssueContent {
          title: "Keep API ordering stable".into(),
          description: String::new(),
          acceptance: Some("Return values in their original order.".into()),
          priority: None,
        },
      },
      idempotency_key: "delivery-pr-qualification".parse().unwrap(),
      created_at: at(1),
    }))
    .await
    .unwrap()
    .issue;
  let (admission, reviewed) = admit_reviewed_issue(&store, &issue, request).await;
  let lineage = store
    .associate_issue_work(mutation(AssociateIssueWork {
      project_id: project,
      issue_id: issue.id,
      request_id: Some(reviewed),
      admission: admission.clone(),
    }))
    .await
    .unwrap()
    .association;

  let mut execution = Arc::into_inner(execution).unwrap_or_else(|| panic!("fixture owns its executor"));
  execution.seeder = Some(Arc::new(Seeder {
    pool: database.pool.clone(),
    seeded: Default::default(),
  }));
  let execution = Arc::new(execution);
  let origin = database.database_time_millis().await + 15 * 60 * 1000;
  let live_tick = |tick| origin + tick;
  let first = execute_delivery(
    &database,
    &admission,
    execution.clone(),
    git.clone(),
    live_tick(10),
    true,
  )
  .await;
  assert_eq!(first.1, key("delivered_for_review"));
  let snapshot = first.0;
  assert!(
    FactoryRunSummaryDiagnostics::from_snapshot(&snapshot)
      .unwrap()
      .completion
      .unwrap()
      .published_pr
  );
  let publishing = snapshot.resolved_terminal_result().unwrap().unwrap().1;
  let original = git.head();
  assert_eq!(git.parent(&original), base);
  assert_eq!(publishing.payload().value()["candidate_revision"], json!(original));
  assert_eq!(lineage.run_id, snapshot.run.id());
  assert_eq!(git.publications.lock().unwrap().len(), 1);
  let monitored = enroll(&store, &snapshot, &lineage, at(live_tick(149))).await;

  let review = PrReworkTrigger::HumanReview { id: 501 };
  let review_note = "Keep the original ordering in the response.";
  let first = round(
    &database,
    &monitored,
    &snapshot,
    &original,
    (review.clone(), review_note),
    &git,
    live_tick(150),
  )
  .await;
  git
    .yield_before_rework
    .lock()
    .unwrap()
    .replace((PostgresStore::new(database.pool.clone()), first.run.id()));
  git.lose_acknowledgement.store(true, Ordering::SeqCst);
  let (reviewed, terminal) =
    execute_delivery(&database, &first, execution.clone(), git.clone(), live_tick(150), true).await;
  assert_eq!(terminal, key("pull_request_updated"));
  assert!(git.yield_before_rework.lock().unwrap().is_none());
  let corrected = assert_verified_update(&reviewed, &original, &git, review_note);
  assert_eq!(git.recoveries.load(Ordering::SeqCst), 1);
  assert_eq!(git.publications.lock().unwrap().len(), 2);

  // The old review cannot admit another Run on a subsequent observation.
  let restarted = PostgresStore::new(database.pool.clone());
  let claim = claim(&database, &restarted, live_tick(300)).await;
  let old_feedback = observation(&monitored, &corrected, &review, live_tick(301));
  assert!(matches!(
    restarted
      .reconcile_pr_rework(&scope(), &claim, &old_feedback, &[review], at(live_tick(301)))
      .await
      .unwrap(),
    PrReworkDecision::Idle
  ));
  assert!(
    restarted
      .finish_pr_monitor(
        &scope(),
        &claim,
        at(live_tick(302)),
        at(live_tick(303)),
        PrMonitorPoll::Retained
      )
      .await
      .unwrap()
  );

  let check = PrReworkTrigger::RequiredCheck {
    id: "901".parse().unwrap(),
  };
  let check_note = "Required check failed: repository tests";
  let second = round(
    &database,
    &monitored,
    &snapshot,
    &corrected,
    (check, check_note),
    &git,
    live_tick(303),
  )
  .await;
  // Backfill the legacy publication projection with an original receipt, a
  // legacy update, and a newer admitted Run without a publication.
  migrate(&database.pool).await.unwrap();
  let issue_store = Arc::new(PostgresStore::new(database.pool.clone()));
  let policy = Arc::new(TrustedNetworkManagementPolicy);
  let reader = Arc::new(issue_review_reader::Reader::default());
  let queries = AuthorizedQueryHandler::new(
    policy.clone(),
    Arc::new(
      IssueCodeReviewHandlers::new(
        issue_store.clone(),
        reader.clone(),
        policy.clone(),
        Arc::new(SystemFactoryExecutionClock),
      )
      .with_execution_reader(Arc::new(IssueExecutionHandlers::new(
        issue_store.clone(),
        issue_store,
        policy,
      ))),
    ),
  );
  let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
  let query = ListIssueCodeReviewsQuery::try_new(issue.project_id, issue.id, None, 1).unwrap();
  let recent = queries.handle_query(&context, query.clone()).await.unwrap();
  let recent = recent.items[0].continuation.as_ref().unwrap();
  assert_eq!(recent.state, IssuePrContinuationState::Queued);
  assert_eq!(recent.runs[0].run_id, second.run.id());
  assert!(recent.runs[0].verified_commit.is_none());
  let published = recent.runs.iter().find(|run| run.run_id == reviewed.run.id()).unwrap();
  assert_eq!(published.verified_commit.as_ref(), Some(&corrected));
  assert_eq!(published.summary, Some(IssuePrSummaryState::Confirmed));
  let recovered = recent.latest_publication.as_ref().unwrap();
  assert_eq!(recovered.run_id, reviewed.run.id());
  assert_eq!(recovered.verified_commit, corrected);
  assert!(
    recovered.verification.is_none(),
    "the pre-0157 receipt has no compact verifier facts"
  );
  let exact_query = query.clone().for_run(Some(reviewed.run.id()));
  sqlx::query("ALTER VIEW factory_run_completion_discovery RENAME TO unavailable_run_completion_discovery")
    .execute(&database.pool)
    .await
    .unwrap();
  let unavailable = queries.handle_query(&context, exact_query.clone()).await;
  sqlx::query("ALTER VIEW unavailable_run_completion_discovery RENAME TO factory_run_completion_discovery")
    .execute(&database.pool)
    .await
    .unwrap();
  assert!(
    matches!(
      unavailable,
      Err(ManagementHandlerError::Application(ApplicationError::Store(
        StoreError::Unavailable
      )))
    ),
    "a failed status query must not report that the authorized publication is missing: {unavailable:?}"
  );
  let historical = queries.handle_query(&context, exact_query).await.unwrap();
  let historical = historical.items[0].continuation.as_ref().unwrap();
  assert_eq!(historical.state, IssuePrContinuationState::Queued);
  assert_eq!(historical.runs.len(), 1);
  assert_eq!(historical.runs[0].verified_commit.as_ref(), Some(&corrected));
  let proof = historical.runs[0].verification.as_ref().unwrap();
  assert!(proof.protected_checks_passed);
  assert_eq!(
    proof.passed_public_targets,
    [
      "tools.tests.test_factory_model_session",
      "tools.tests.test_factory_stand_flow"
    ]
  );
  assert_eq!(reader.reads.load(Ordering::SeqCst), 0);
  let (checked, terminal) = execute_delivery(
    &database,
    &second,
    execution.clone(),
    git.clone(),
    live_tick(303),
    false,
  )
  .await;
  assert_eq!(terminal, key("pull_request_updated"));
  let checked_head = assert_verified_update(&checked, &corrected, &git, check_note);
  assert_eq!(git.publications.lock().unwrap().len(), 3);

  let third = round(
    &database,
    &monitored,
    &snapshot,
    &checked_head,
    (
      PrReworkTrigger::HumanReview { id: 502 },
      "Keep the public response stable.",
    ),
    &git,
    live_tick(450),
  )
  .await;
  let concurrent = git.commit(Some(&checked_head), "Human updated the PR");
  git.move_head(checked_head.as_str(), &concurrent);
  let (conflicted, _) = execute_delivery(&database, &third, execution, git.clone(), live_tick(450), false).await;
  let diagnostics = FactoryRunSummaryDiagnostics::from_snapshot(&conflicted).unwrap();
  assert_eq!(
    diagnostics.completion.unwrap().publication_failure,
    Some(FactoryPublicationRejection::PublicationConflict)
  );
  assert_eq!(git.head(), concurrent);
  assert_eq!(git.publications.lock().unwrap().len(), 3);

  let monitor = retained_monitor(&restarted, &monitored).await;
  assert_eq!(monitor.origin_run_id, snapshot.run.id());
  assert_eq!(monitor.observation.unwrap().head.as_ref(), Some(&checked_head));
  assert_eq!(monitor.runs.len(), 3);
  assert_eq!(monitor.runs[1].head, corrected);
  assert_eq!(monitor.runs[1].reasons, [IssuePrReworkReason::RequiredCheck]);
  assert_eq!(monitor.runs[2].head, original);
  assert_eq!(monitor.runs[2].reasons, [IssuePrReworkReason::HumanReview]);
  // Later reviews exercise stops at the input, credential and execution boundaries.
  for (id, tick, expected) in [
    (503, 600, "input_preparation_failed"),
    (504, 650, "credentials_unavailable"),
    (505, 700, "execution_timed_out"),
  ] {
    let tick = live_tick(tick);
    let admission = round(
      &database,
      &monitored,
      &snapshot,
      &concurrent,
      (PrReworkTrigger::HumanReview { id }, "Check the latest response."),
      &git,
      tick,
    )
    .await;
    let stopped = admission.run.id();
    let store = Arc::new(PostgresStore::new(database.pool.clone()));
    let claim = requirements_contract::claim_run(store.as_ref(), stopped, tick).await;
    let inputs: Arc<dyn FactoryFlowInputPreparer> = if id == 503 {
      Arc::new(MissingRetainedManifest)
    } else {
      Arc::new(flow_contract::Inputs)
    };
    let owner = qualification_owner(
      store.clone(),
      &admission,
      Arc::new(StoppedCoder {
        pool: database.pool.clone(),
        timed_out: id == 505,
      }),
      inputs,
    );
    for at_tick in tick + 1..tick + 20 {
      owner.reconcile_flow(stopped, claim.id, at(at_tick)).await.unwrap();
      if store.factory_run_snapshot(stopped).await.unwrap().run.state() == FactoryRunState::Stopped {
        break;
      }
    }
    let page = queries
      .handle_query(&context, query.clone().for_run(Some(stopped)))
      .await
      .unwrap();
    let result = page.items[0].continuation.as_ref().unwrap();
    assert_eq!(result.state, IssuePrContinuationState::Blocked);
    assert_eq!(serde_json::to_value(result.reason).unwrap(), json!(expected));
    assert_eq!(result.runs[0].run_id, stopped);
    assert_eq!(result.runs[0].failure, result.reason);
    assert_eq!(
      result.runs[0].failure_input.as_ref(),
      (id == 503).then(|| key("retained_deliverable_manifest")).as_ref(),
    );
    if id != 505 {
      sqlx::query("UPDATE factory_runs SET state='cancelled' WHERE id=$1")
        .bind(stopped.as_uuid())
        .execute(&database.pool)
        .await
        .unwrap();
    }
  }
  assert!(
    retained_monitor(&restarted, &monitored)
      .await
      .runs
      .iter()
      .all(|row| row.association.run_id != checked.run.id())
  );
  let page = queries.handle_query(&context, query.clone()).await.unwrap();
  let card = serde_json::to_value(page.items[0].continuation.as_ref().unwrap()).unwrap();
  assert_eq!(card["latest_publication"]["verified_commit"], json!(checked_head));
  assert_eq!(card["latest_publication"]["run_id"], json!(checked.run.id()));
  assert_eq!(
    card["latest_publication"]["verification"]["passed_public_targets"],
    json!([
      "tools.tests.test_factory_model_session",
      "tools.tests.test_factory_stand_flow"
    ])
  );
  for narrow_collection in [true, false] {
    let restricted = Arc::new(ViewOnlyRun {
      allowed: reviewed.run.id(),
      narrow_collection,
    });
    let restricted_store = Arc::new(PostgresStore::new(database.pool.clone()));
    let restricted_queries = AuthorizedQueryHandler::new(
      restricted.clone(),
      Arc::new(
        IssueCodeReviewHandlers::new(
          restricted_store.clone(),
          reader.clone(),
          restricted.clone(),
          Arc::new(SystemFactoryExecutionClock),
        )
        .with_execution_reader(Arc::new(IssueExecutionHandlers::new(
          restricted_store.clone(),
          restricted_store,
          restricted,
        ))),
      ),
    );
    let restricted_page = restricted_queries.handle_query(&context, query.clone()).await.unwrap();
    let visible = restricted_page.items[0].continuation.as_ref().unwrap();
    assert_eq!(
      visible
        .latest_publication
        .as_ref()
        .map(|receipt| &receipt.verified_commit),
      Some(&corrected)
    );
    assert_eq!(
      visible.runs.iter().map(|run| run.run_id).collect::<Vec<_>>(),
      [reviewed.run.id()],
      "the visible history must fill past Runs denied by the instance policy"
    );
    let denied = restricted_queries
      .handle_query(&context, query.clone().for_run(Some(checked.run.id())))
      .await
      .unwrap();
    assert!(denied.items.is_empty());
  }

  // The Issue list only needs the outcome and lifecycle of its linked Runs.
  // These tables are needed for full Build diagnostics, not the Issue status.
  let mut locked = database.pool.begin().await.unwrap();
  sqlx::query("LOCK TABLE factory_run_budgets, factory_flow_build_intents, factory_flow_build_executions IN ACCESS EXCLUSIVE MODE")
    .execute(&mut *locked)
    .await
    .unwrap();
  let listed = tokio::time::timeout(
    std::time::Duration::from_secs(3),
    queries.handle_query(&context, query.clone()),
  )
  .await;
  locked.rollback().await.unwrap();
  let listed = listed
    .expect("the Issue list must not wait on Factory Run Build diagnostics")
    .unwrap();
  let listed = listed.items[0].continuation.as_ref().unwrap();
  assert_eq!(listed.origin_run_id, Some(snapshot.run.id()));
  assert_eq!(
    listed.latest_publication.as_ref().unwrap().verified_commit,
    checked_head
  );
  assert_eq!(listed.runs.len(), 3);
  // An exact read of historical evidence must work independently of the
  // collection's latest publication pointer.
  sqlx::query(
    "UPDATE delivery_pr_rework_intents SET publication_attempt_id=NULL,published_at_millis=NULL WHERE run_id=$1",
  )
  .bind(checked.run.id().as_uuid())
  .execute(&database.pool)
  .await
  .unwrap();
  let page = queries.handle_query(&context, query.clone()).await.unwrap();
  let previous = page.items[0]
    .continuation
    .as_ref()
    .unwrap()
    .latest_publication
    .as_ref()
    .unwrap();
  assert_eq!(previous.verified_commit, corrected);
  let exact = queries
    .handle_query(&context, query.for_run(Some(checked.run.id())))
    .await
    .unwrap();
  let exact = &exact.items[0].continuation.as_ref().unwrap().runs[0];
  assert_eq!(exact.verified_commit.as_ref(), Some(&checked_head));
  assert_eq!(
    exact.verification.as_ref().unwrap().passed_public_targets,
    [
      "tools.tests.test_factory_model_session",
      "tools.tests.test_factory_stand_flow"
    ]
  );
  database.cleanup().await;
}

struct MissingRetainedManifest;

#[async_trait]
impl FactoryFlowInputPreparer for MissingRetainedManifest {
  async fn prepare(
    &self,
    snapshot: &FactoryRunSnapshot,
    target: &FactoryNodeTarget,
  ) -> Result<FlowNodeInput, ApplicationError> {
    if target.node.as_str() == "implementation" {
      return Err(ApplicationError::ContextInputUnavailable {
        input: key("retained_deliverable_manifest"),
        failure: ApplicationFailure::NotFound,
      });
    }
    flow_contract::Inputs.prepare(snapshot, target).await
  }
}

struct StoppedCoder {
  pool: sqlx::PgPool,
  timed_out: bool,
}

#[async_trait]
impl FactoryNodeExecutor for StoppedCoder {
  async fn observe(
    &self,
    request: FactoryNodeExecutionRequest<'_>,
  ) -> Result<FactoryNodeExecutionStep, ApplicationError> {
    assert_eq!(request.input.node().as_str(), "implementation");
    let intent = request.build.expect("Coder has an ordinary Build intent");
    let (build, attempt, job) = (BuildId::generate(), AttemptId::generate(), JobId::generate());
    postgres_support::factory_build::seed_factory_build(
      &self.pool,
      request.input.exact_resource().unwrap(),
      RepositoryVersion::INITIAL,
      intent.profile().build_configuration.id(),
      build,
      attempt,
      job,
    )
    .await;
    Ok(FactoryNodeExecutionStep::ExecutionStopped {
      execution_timed_out: self.timed_out,
      execution_not_started: !self.timed_out,
      credential_check_failed: !self.timed_out,
      credential_check_failure: (!self.timed_out).then_some(CredentialCheckFailure::SignIn),
      environment_failure: None,
      execution: Some(Box::new(
        FlowBuildExecution::new(intent, build, attempt, vec![job]).unwrap(),
      )),
      usage: BudgetUsage::default(),
      rejection: None,
    })
  }

  async fn cancel(
    &self,
    _: FactoryNodeExecutionRequest<'_>,
    _: Timestamp,
  ) -> Result<FactoryNodeCancellationStep, ApplicationError> {
    panic!("a refused Coder never starts")
  }
}

struct ViewOnlyRun {
  allowed: FactoryRunId,
  narrow_collection: bool,
}

#[async_trait]
impl ManagementAuthorizationPolicy for ViewOnlyRun {
  async fn authorize(
    &self,
    _: &ManagementRequestContext,
    _: ManagementAction,
    resource: &ManagementResource,
  ) -> Result<ManagementAuthorizationGrant, ManagementAuthorizationDenial> {
    let visibility = if resource.kind() == ManagementResourceKind::FactoryRun
      && (self.narrow_collection || resource.identity().is_some())
    {
      let permitted = ManagementResource::instance(
        ManagementResourceKind::FactoryRun,
        ManagementResourceIdentity::new(self.allowed.to_string()).unwrap(),
      )
      .unwrap();
      ManagementVisibility::restricted([permitted]).unwrap()
    } else {
      ManagementVisibility::all()
    };
    Ok(ManagementAuthorizationGrant::new(visibility))
  }
}

fn mutation<T>(request: T) -> ManagementMutation<T> {
  octacity_server_store::testing::management_mutation_with_request(request, "delivery-pr-qualification")
}

fn scope() -> octacity_server_store::ManagementSecurityScope {
  octacity_server_store::ManagementSecurityScope::trusted_network()
}

async fn admit_reviewed_issue(
  store: &PostgresStore,
  issue: &IssueRevision,
  mut prepared: AdmitFactoryWork,
) -> (PublishedFactoryAdmission, IssueExecutionRequestId) {
  let original = &prepared.work;
  let exact = original.subject().repository().unwrap();
  let reviewed = store
    .request_issue_execution(mutation(RequestIssueExecution {
      snapshot_digest: None,
      admission_classification: None,
      id: IssueExecutionRequestId::generate(),
      intent: RequestIssueExecutionIntent {
        project_id: issue.project_id,
        issue_id: issue.id,
        expected_version: issue.version,
        target: IssueExecutionTarget {
          configuration_id: original.configuration().id(),
          configuration_version: original.configuration().version(),
          repository_id: exact.repository_id(),
          repository_version: RepositoryVersion::INITIAL,
          source: RepositorySourceSelection::ExactRevision(exact.base_revision().clone()),
          mapping: IssueExecutionMapping::TitleDescriptionAcceptanceV1,
          predecessor_run: None,
        },
        expected_snapshot_digest: None,
        classification: None,
      },
      idempotency_key: "qualification-reviewed-work".parse().unwrap(),
      requested_at: prepared.admitted_at,
    }))
    .await
    .unwrap()
    .request;
  let artifacts = WorkArtifacts::new(
    FactoryArtifactReference::new(ArtifactId::generate(), reviewed.task_digest, reviewed.task_size).unwrap(),
    FactoryArtifactReference::new(
      ArtifactId::generate(),
      reviewed.acceptance_digest,
      reviewed.acceptance_size,
    )
    .unwrap(),
    vec![],
  )
  .unwrap();
  let work = WorkEnvelope::new(
    original.id(),
    original.configuration().clone(),
    reviewed.external_identity(),
    original.subject().clone(),
    artifacts,
    WorkClassification::new(original.priority(), original.risk(), original.metadata().clone()),
  )
  .unwrap();
  prepared.run = FactoryRun::admitted(prepared.run.id(), &work);
  prepared.work = work;
  prepared.probe.external_identity = reviewed.external_identity();
  prepared.probe.idempotency_key = reviewed.admission_key();
  let admitted = store.admit_factory_work(mutation(prepared)).await.unwrap();
  (admitted.admission, reviewed.id)
}

async fn enroll(
  store: &PostgresStore,
  origin: &FactoryRunSnapshot,
  lineage: &IssueWorkAssociation,
  enrolled_at: Timestamp,
) -> IssueCodeReviewAssociation {
  let confirmed = confirmed_pr_monitor_publication(
    origin,
    lineage,
    origin.work.configuration(),
    origin.admitted_flow.closure().root(),
  )
  .unwrap()
  .expect("only the exact trusted Delivery receipt can enroll");
  let selection: IssueCodeReviewSelection = serde_json::from_value(json!({
    "source": {
      "installation":{"identity":"local-forge","version":"v1","digest":FactoryDigest::from_bytes([1;32])},
      "capability":{"identity":"reviews","version":"v1","digest":FactoryDigest::from_bytes([2;32])},
      "configuration":{"identity":"review-config","version":"v1","digest":FactoryDigest::from_bytes([3;32])},
      "resource":{"identity":"review-repository","version":"v1","digest":FactoryDigest::from_bytes([4;32])}
    }, "item":{"resource":NATIVE_REPOSITORY,"item":confirmed.review_id}
  }))
  .unwrap();
  let observation = IssueCodeReviewObservation {
    selection: selection.clone(),
    observed_at: confirmed.observed_at,
    title: None,
    number: Some(REVIEW_ID.parse().unwrap()),
    url: confirmed.url,
    author: None,
    state: Some(IssueCodeReviewState::Open),
    draft: Some(false),
    head: Some(confirmed.binding.candidate.candidate_revision().clone()),
    base: None,
    changed_files: None,
    additions: None,
    deletions: None,
    review: None,
    checks: None,
    check_details: None,
  };
  let issue = store.issue(lineage.project_id, lineage.issue_id, None).await.unwrap();
  let association = store
    .attach_issue_code_review(mutation(AttachIssueCodeReview {
      intent: AttachIssueCodeReviewIntent {
        project_id: issue.project_id,
        issue_id: issue.id,
        expected_version: issue.version,
        selection,
        binding: Some(confirmed.binding),
      },
      observation,
      provenance: IssueCodeReviewProvenance::Delivery {
        receipt: confirmed.publication.receipt,
      },
      idempotency_key: "qualification-pr".parse().unwrap(),
      attached_at: enrolled_at,
    }))
    .await
    .unwrap()
    .association;
  store
    .enroll_pr_monitor(
      &scope(),
      &association,
      FactoryDigest::from_bytes([5; 32]),
      &confirmed.branch,
      std::num::NonZeroU16::new(6),
      enrolled_at,
    )
    .await
    .unwrap();
  association
}

async fn claim(database: &postgres_support::TestDatabase, store: &PostgresStore, tick: i64) -> PrMonitorClaim {
  // The execution fixtures use logical time. The fenced Store also checks the actual database deadline.
  let expires = at(database.database_time_millis().await.max(tick) + 60_000);
  let mut claims = store.claim_pr_monitors(&scope(), at(tick), expires, 1).await.unwrap();
  claims.pop().expect("one enrolled PR is due")
}

fn observation(
  monitored: &IssueCodeReviewAssociation,
  head: &ImmutableRevision,
  trigger: &PrReworkTrigger,
  tick: i64,
) -> IssueCodeReviewObservation {
  let check_details = if let PrReworkTrigger::RequiredCheck { id } = trigger {
    Some(IssueExternalChecks {
      source: IssueExternalCheckSource::ExternalCi,
      head: head.clone(),
      observed_at: at(tick),
      has_more: false,
      items: vec![IssueExternalCheck {
        id: id.as_str().parse().unwrap(),
        name: "repository tests".parse().unwrap(),
        producer: Some("ci".parse().unwrap()),
        state: IssueCheckState::Fail,
        required: Some(true),
      }],
    })
  } else {
    None
  };
  IssueCodeReviewObservation {
    selection: monitored.selection.clone(),
    observed_at: at(tick),
    title: None,
    number: Some(REVIEW_ID.parse().unwrap()),
    url: None,
    author: None,
    state: Some(IssueCodeReviewState::Open),
    draft: Some(false),
    head: Some(head.clone()),
    base: None,
    changed_files: None,
    additions: None,
    deletions: None,
    review: check_details.is_none().then(|| "changes_requested".parse().unwrap()),
    checks: None,
    check_details,
  }
}

async fn retained_monitor(store: &PostgresStore, monitored: &IssueCodeReviewAssociation) -> IssuePrMonitor {
  store
    .issue_code_reviews(ReadIssueCodeReviews {
      project_id: monitored.project_id,
      issue_id: monitored.issue_id,
      scope: scope(),
      visibility: IssueCodeReviewRepositoryVisibility::all(),
      run_visibility: FactoryRunListVisibility::all(),
      run_id: None,
      boundary: None,
      after: None,
      limit: 1,
    })
    .await
    .unwrap()
    .items
    .pop()
    .unwrap()
    .monitor
    .unwrap()
}

async fn round(
  database: &postgres_support::TestDatabase,
  monitored: &IssueCodeReviewAssociation,
  original: &FactoryRunSnapshot,
  head: &ImmutableRevision,
  (trigger, note): (PrReworkTrigger, &str),
  git: &Arc<LocalReview>,
  tick: i64,
) -> PublishedFactoryAdmission {
  let store = Arc::new(PostgresStore::new(database.pool.clone()));
  let claim = claim(database, &store, tick).await;
  let observed = observation(monitored, head, &trigger, tick);
  let feedback = [(trigger.digest(), vec![note.parse().unwrap()])].into();
  let PrReworkDecision::Ready(intent) = store
    .reconcile_pr_rework_with_feedback(&scope(), &claim, &observed, &[trigger], &feedback, at(tick))
    .await
    .unwrap()
  else {
    panic!("expected one eligible rework intent for {head}")
  };
  let request = rework_request(store.clone(), git.clone(), &intent, tick).await;
  assert_eq!(request.work.subject().repository().unwrap().base_revision(), head);
  assert_eq!(
    request.flow.code_pins()[0].subject.base_revision(),
    head,
    "Coder's declared repository must start from the PR head even when main still points to the original base"
  );
  let applied = store
    .admit_pr_rework(&claim, &intent, at(tick), mutation(request.clone()))
    .await
    .unwrap();
  let restarted = PostgresStore::new(database.pool.clone());
  let replayed = restarted
    .admit_pr_rework(&claim, &intent, at(tick), mutation(request))
    .await
    .unwrap();
  assert_eq!(applied.disposition, StoreMutationDisposition::Applied);
  assert_eq!(replayed.disposition, StoreMutationDisposition::Replayed);
  assert_eq!(replayed.admission, applied.admission);
  assert!(
    restarted
      .finish_pr_monitor(&scope(), &claim, at(tick + 1), at(tick + 2), PrMonitorPoll::Retained)
      .await
      .unwrap()
  );
  let snapshot = restarted
    .factory_run_snapshot(replayed.admission.run.id())
    .await
    .unwrap();
  let input = snapshot.flow.data.incoming[0].payload().value();
  assert_eq!(input["head"], json!(head));
  assert_eq!(input["remediation"], json!([note]));
  let material = PrReworkMaterial::from_publication(original, intent.publication())
    .unwrap()
    .unwrap()
    .0;
  assert_eq!(input["material"]["inventory"], json!(material.inventory));
  assert_eq!(
    input["material"]["accepted_contract"],
    json!(material.accepted_contract)
  );
  assert_eq!(input["material"]["verification"], json!(material.verification));
  replayed.admission
}

async fn rework_request(
  store: Arc<PostgresStore>,
  git: Arc<LocalReview>,
  intent: &PrReworkIntent,
  tick: i64,
) -> AdmitFactoryWork {
  let (origin, version) = store.pr_rework_origin(intent).await.unwrap();
  let exact = origin.subject().repository().unwrap();
  let probe = intent.probe(&scope()).unwrap();
  let command = FactoryWorkAdmissionIntent {
    project_id: exact.project_id(),
    configuration_id: origin.configuration().id(),
    configuration_version: origin.configuration().version(),
    repository_id: Some(exact.repository_id()),
    repository_version: Some(version),
    external_identity: probe.external_identity.clone(),
    source: RepositorySourceSelection::ExactRevision(intent.head().clone()).into(),
    artifacts: origin.artifacts().clone(),
    classification: WorkClassification::new(origin.priority(), origin.risk(), origin.metadata().clone()),
    profile_overrides: origin.profile_overrides().clone(),
    idempotency_key: probe.idempotency_key.clone(),
    admitted_at: at(tick),
  };
  let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
  FactoryAdmissionHandlers::new(store.clone(), git)
    .with_repositories(store)
    .prepare_pr_rework(&context, command, probe, origin.configuration(), Default::default())
    .await
    .unwrap()
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum CheckoutFixture {
  MovingWithoutCapture,
  RenamedReworkOutcome,
  CompatibleCoderSchema,
  ExactCoder,
  ExactCoderWithoutCapture,
  IndependentPin,
}

fn with_code_source(
  admission: PublishedFactoryAdmission,
  checkout: CheckoutFixture,
) -> (PublishedFactoryAdmission, RepositoryDefinition) {
  let previous = &admission.flow;
  let root = previous.closure().definition(previous.closure().root()).unwrap();
  let mut schemas = previous.data_schemas().to_vec();
  let changed_coder = (checkout == CheckoutFixture::CompatibleCoderSchema).then(|| {
    let reference = root.node(&key("implementation")).unwrap().input_schema().unwrap();
    let schema = schemas
      .iter_mut()
      .find(|schema| schema.reference() == reference)
      .unwrap();
    *schema = FlowDataSchema::new(
      reference.identity().clone(),
      key("pr-rework-v2"),
      schema.shape().clone(),
    )
    .unwrap();
    (json!(reference), json!(schema.reference()))
  });
  let exact = admission.work.subject().repository().unwrap();
  let mut repository = flow_contract::check_repository_fixture(root, exact).unwrap();
  let main: SourceReference = "refs/heads/main".parse().unwrap();
  repository.definition.selection.allowed_references.insert(main.clone());
  repository.definition.selection.default_reference = Some(main);
  let mut sources = root.code_sources().unwrap().clone();
  let source = sources.get_mut(&key("code")).unwrap();
  source.repository = repository_reference(&repository).unwrap();
  source.selection = RepositorySourceSelection::DefaultReference;
  let root = {
    if checkout == CheckoutFixture::IndependentPin {
      let mut independent = source.clone();
      independent.selection = RepositorySourceSelection::ExactRevision(exact.base_revision().clone());
      sources.insert(key("independent"), independent);
    }
    let nodes = root
      .nodes()
      .iter()
      .map(|node| {
        let mut wire = serde_json::to_value(node).unwrap();
        if let Some((old, new)) = &changed_coder {
          replace_coder_reference(&mut wire, old, new);
        }
        if checkout == CheckoutFixture::RenamedReworkOutcome && node.key() == root.entry() {
          wire = serde_json::from_str(&wire.to_string().replace("\"pr_rework\"", "\"correct_from_pr\"")).unwrap();
        }
        if node.key().as_str() == "implementation" {
          if matches!(
            checkout,
            CheckoutFixture::ExactCoder | CheckoutFixture::ExactCoderWithoutCapture
          ) {
            wire["code"]["revision"] = json!({"kind":"exact_revision", "revision":exact.base_revision()});
          }
          if matches!(
            checkout,
            CheckoutFixture::ExactCoderWithoutCapture | CheckoutFixture::MovingWithoutCapture
          ) {
            assert!(
              wire["context_binding"]
                .as_object_mut()
                .unwrap()
                .remove("capture_on_work_base_when_present")
                .is_some()
            );
          }
        } else if checkout == CheckoutFixture::IndependentPin && node.key().as_str() == "tests_on_base" {
          wire["code"]["source"] = json!("independent");
        }
        serde_json::from_value(wire).unwrap()
      })
      .collect();
    FlowDefinition::new(FlowDefinitionInput {
      id: root.reference().id(),
      version: root.reference().version(),
      input_schema: root.input_schema().cloned(),
      entry: root.entry().clone(),
      nodes,
      transitions: root
        .transitions()
        .iter()
        .map(|edge| {
          if checkout == CheckoutFixture::RenamedReworkOutcome
            && edge.predecessor() == root.entry()
            && edge.outcome() == &key("pr_rework")
          {
            FlowTransition::new(
              edge.predecessor().clone(),
              key("correct_from_pr"),
              edge.target().clone(),
            )
          } else {
            edge.clone()
          }
        })
        .collect(),
      terminals: root.terminals().to_vec(),
      context_projections: root.context_projections().to_vec(),
      data_projections: root.data_projections().to_vec(),
      execution: root.execution().clone(),
    })
    .unwrap()
  };
  let root = root.with_code_sources(sources).unwrap();
  let pins = root
    .code_sources()
    .unwrap()
    .keys()
    .cloned()
    .map(|source| FlowCodePin {
      definition: root.reference(),
      source,
      subject: exact.clone(),
    })
    .collect();
  let run = FlowRun::root(&admission.run, root.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&run).unwrap();
  let flow = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(root.reference(), vec![root]).unwrap(),
    previous.limits().clone(),
    run,
    cycle,
    previous.wip_limits(),
  )
  .unwrap()
  .with_data_schemas(schemas)
  .unwrap()
  .with_pool_settings(previous.pool_settings().clone())
  .unwrap()
  .with_execution_bindings(previous.execution_bindings().to_vec())
  .unwrap()
  .with_code_pins(pins, exact.project_id())
  .unwrap();
  (PublishedFactoryAdmission { flow, ..admission }, repository.definition)
}

fn replace_coder_reference(value: &mut serde_json::Value, old: &serde_json::Value, new: &serde_json::Value) {
  if value == old {
    *value = new.clone();
    return;
  }
  match value {
    serde_json::Value::Object(fields) => {
      for value in fields.values_mut() {
        replace_coder_reference(value, old, new);
      }
    }
    serde_json::Value::Array(items) => {
      for value in items {
        replace_coder_reference(value, old, new);
      }
    }
    _ => (),
  }
}

fn assert_verified_update(
  run: &FactoryRunSnapshot,
  expected: &ImmutableRevision,
  git: &LocalReview,
  note: &str,
) -> ImmutableRevision {
  let head = git.head();
  assert_eq!(&git.parent(&head), expected);
  let (verified, checks, summary) = IssuePrContinuationRun::retained_publication(run, expected, REVIEW_ID).unwrap();
  assert_eq!(head, verified);
  assert_eq!(summary, Some(IssuePrSummaryState::Confirmed));
  let checks = checks.unwrap();
  assert!(checks.protected_checks_passed);
  assert!(!checks.passed_public_targets.is_empty());
  let coder = run
    .flow
    .data
    .inputs
    .iter()
    .find(|input| input.node().as_str() == "implementation")
    .unwrap();
  assert_eq!(coder.exact_resource().unwrap().base_revision(), expected);
  let payload = coder.payload().value().to_string();
  assert!(payload.contains(note));
  assert!(!payload.contains("protected_inventory"));
  head
}

async fn execute_delivery(
  database: &postgres_support::TestDatabase,
  admission: &PublishedFactoryAdmission,
  execution: Arc<flow_contract::Execution>,
  publisher: Arc<LocalReview>,
  start: i64,
  legacy_receipt: bool,
) -> (FactoryRunSnapshot, FactoryKey) {
  let new_store = || Arc::new(PostgresStore::new(database.pool.clone()));
  let mut store = new_store();
  let id = admission.run.id();
  let mut claim = requirements_contract::claim_run(store.as_ref(), id, start).await;
  let make_owner =
    |store| delivery_qualification_owner(store, admission, &execution, publisher.clone(), legacy_receipt);
  let mut owner = make_owner(store.clone());
  for tick in start + 1..start + 130 {
    execution.clock.store(tick, Ordering::SeqCst);
    match owner.reconcile_flow(id, claim.id, at(tick)).await {
      Err(ApplicationError::Store(StoreError::Conflict { .. }))
        if publisher.yielded_during_read.swap(false, Ordering::SeqCst) =>
      {
        assert_eq!(publisher.publications.lock().unwrap().len(), 1);
        assert!(!publisher.acknowledgement_lost.load(Ordering::SeqCst));
        claim = requirements_contract::claim_run(store.as_ref(), id, tick).await;
      }
      Ok(FactoryFlowStep::Waiting) if publisher.acknowledgement_lost.swap(false, Ordering::SeqCst) => {
        let waiting = store.factory_run_snapshot(id).await.unwrap();
        assert!(waiting.current_claim.is_none());
        let publication = waiting
          .flow
          .attempts
          .iter()
          .find(|row| row.node_key() == &key("publish_pull_request"))
          .unwrap();
        assert_eq!(
          waiting.recovering_action(publication.id()),
          Some(&FlowResultRejection::PublicationUnconfirmed)
        );
        store = new_store();
        claim = requirements_contract::claim_run(store.as_ref(), id, tick).await;
        owner = make_owner(store.clone());
        publisher.recoveries.fetch_add(1, Ordering::SeqCst);
      }
      Ok(FactoryFlowStep::Advanced | FactoryFlowStep::Waiting) => {}
      Ok(FactoryFlowStep::Resolved(terminal)) => {
        return (store.factory_run_snapshot(id).await.unwrap(), terminal);
      }
      progress => panic!("released Delivery at tick {tick}: {progress:?}"),
    }
  }
  let run = store.factory_run_snapshot(id).await.unwrap();
  panic!(
    "released Delivery did not resolve: {:?}",
    FactoryRunSummaryDiagnostics::from_snapshot(&run).unwrap()
  );
}

const REVIEW_BRANCH: &str = "refs/heads/delivery";
const REVIEW_ID: &str = "23";
const NATIVE_REPOSITORY: &str = "417";

struct LocalReview {
  root: tempfile::TempDir,
  publications: Mutex<Vec<FactoryCandidatePublication>>,
  lose_acknowledgement: AtomicBool,
  acknowledgement_lost: AtomicBool,
  unavailable_observation: AtomicBool,
  yield_before_rework: Mutex<Option<(PostgresStore, FactoryRunId)>>,
  yielded_during_read: AtomicBool,
  recoveries: std::sync::atomic::AtomicUsize,
}

impl LocalReview {
  fn new() -> Self {
    let remote = Self {
      root: tempfile::tempdir().unwrap(),
      publications: Mutex::default(),
      lose_acknowledgement: AtomicBool::new(false),
      acknowledgement_lost: AtomicBool::new(false),
      unavailable_observation: AtomicBool::new(false),
      yield_before_rework: Mutex::default(),
      yielded_during_read: AtomicBool::new(false),
      recoveries: Default::default(),
    };
    remote.git(&["init", "--bare", "--object-format=sha1"], "");
    remote
  }

  fn git(&self, arguments: &[&str], input: &str) -> String {
    let mut child = Command::new("git")
      .arg("-C")
      .arg(self.root.path())
      .args([
        "-c",
        "user.name=Delivery qualification",
        "-c",
        "user.email=delivery@example.test",
        "-c",
        "commit.gpgsign=false",
      ])
      .env("GIT_AUTHOR_DATE", "2000-01-01T00:00:00Z")
      .env("GIT_COMMITTER_DATE", "2000-01-01T00:00:00Z")
      .args(arguments)
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
      output.status.success(),
      "local git {arguments:?}: {}",
      String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
  }

  fn commit(&self, parent: Option<&ImmutableRevision>, message: &str) -> ImmutableRevision {
    let blob = self.git(&["hash-object", "-w", "--stdin"], &format!("{message}\n"));
    let tree = self.git(&["mktree"], &format!("100644 blob {blob}\tresult.txt\n"));
    let mut args = vec!["commit-tree", &tree, "-m", message];
    if let Some(parent) = parent {
      args.extend(["-p", parent.as_str()]);
    }
    self.git(&args, "").parse().unwrap()
  }

  fn head(&self) -> ImmutableRevision {
    self.git(&["rev-parse", REVIEW_BRANCH], "").parse().unwrap()
  }

  fn parent(&self, revision: &ImmutableRevision) -> ImmutableRevision {
    let parents = self.git(&["show", "-s", "--format=%P", revision.as_str()], "");
    assert_eq!(parents.split_whitespace().count(), 1);
    parents.parse().unwrap()
  }

  fn move_head(&self, expected: &str, revision: &ImmutableRevision) {
    self.git(&["update-ref", REVIEW_BRANCH, revision.as_str(), expected], "");
  }
}

#[async_trait]
impl RevisionResolver for LocalReview {
  async fn resolve(&self, request: RevisionResolutionRequest) -> Result<ImmutableRevision, RevisionResolutionError> {
    let source = match request.selection {
      RepositorySourceSelection::ExactRevision(sha) => sha.to_string(),
      RepositorySourceSelection::Reference(reference) => reference.to_string(),
      RepositorySourceSelection::DefaultReference => panic!("admission resolves the default reference first"),
    };
    Ok(self.git(&["rev-parse", "--verify", &source], "").parse().unwrap())
  }
}

#[async_trait]
impl FactoryCandidatePublisher for LocalReview {
  async fn publish_rework(
    &self,
    request: &FactoryCandidatePublicationRequest,
    admission: octacity_server_application::FactoryReviewUpdateAdmission<'_>,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    admission.dispatch(request.started_at, self.publish(request)).await?
  }

  async fn observe(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
    if self.unavailable_observation.swap(false, Ordering::SeqCst) {
      return Err(ApplicationError::unavailable());
    }
    let found = self
      .publications
      .lock()
      .unwrap()
      .iter()
      .find(|row| row.operation_id == request.operation_id)
      .cloned();
    if found.is_none() && request.rework.as_ref().is_some_and(|update| update.head != self.head()) {
      return Err(ApplicationError::PreconditionFailed);
    }
    if found.is_none() && request.rework.is_some() {
      let yield_claim = self.yield_before_rework.lock().unwrap().take();
      if let Some((store, run)) = yield_claim {
        let snapshot = store.factory_run_snapshot(run).await.unwrap();
        store
          .yield_factory_run_claim(
            run,
            snapshot.run.version(),
            snapshot.current_claim.unwrap().id,
            request.started_at,
          )
          .await
          .unwrap();
        self.yielded_during_read.store(true, Ordering::SeqCst);
      }
    }
    Ok(found)
  }

  async fn publish(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    let candidate = request.candidate.candidate_revision();
    assert_eq!(&self.parent(candidate), request.candidate.exact().base_revision());
    if let Some(update) = &request.rework {
      assert_eq!(update.review.as_str(), REVIEW_ID);
      assert_eq!(update.repository.as_str(), NATIVE_REPOSITORY);
      assert_eq!(update.branch.as_str(), REVIEW_BRANCH);
      assert_eq!(self.publications.lock().unwrap()[0].receipt, update.publication);
      self.move_head(update.head.as_str(), candidate);
    } else {
      assert!(
        self.publications.lock().unwrap().is_empty(),
        "only one PR may be created"
      );
      self.move_head(&"0".repeat(40), candidate);
    }
    let mut facts = FactoryPublicationFacts::new(
      REVIEW_BRANCH.into(),
      candidate.clone(),
      REVIEW_ID.into(),
      FactoryReviewState::Open,
    )
    .unwrap()
    .with_review_url("https://forge.example/team/repository/pull/23".parse().unwrap())
    .unwrap();
    if request.rework.is_some() {
      facts = facts.with_summary_observation(FactoryReviewSummaryObservation::Confirmed);
    }
    let publication = FactoryCandidatePublication {
      operation_id: request.operation_id,
      candidate: request.candidate.clone(),
      receipt: request.operation_id,
      facts,
      usage: Default::default(),
    };
    self.publications.lock().unwrap().push(publication.clone());
    if self.lose_acknowledgement.swap(false, Ordering::SeqCst) {
      self.acknowledgement_lost.store(true, Ordering::SeqCst);
      self.unavailable_observation.store(true, Ordering::SeqCst);
      return Err(ApplicationError::unavailable());
    }
    Ok(publication)
  }

  async fn cancel(
    &self,
    _: &FactoryCandidatePublicationRequest,
    _: Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    panic!("qualification does not cancel a publication")
  }
}
