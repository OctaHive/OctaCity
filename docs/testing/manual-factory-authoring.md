# Clean-state manual Factory authoring

For the operator procedure, see
[build a Factory pipeline from an empty Project](../operations/factory-pipeline-authoring.md).
This guide describes qualification fixtures and their evidence, not required
business definitions for a deployment.

The Console setup regressions additionally exercise creating an AI step without
editing schemas, explicit Work attachment, computed/manual budgets, access review
and cancellation, and retained advanced controls. Run:

```sh
cd ui
pnpm exec vitest run src/features/factory/StepExecutor.test.tsx src/features/factory/BudgetSettings.test.tsx src/features/factory/FlowGraphEditor.test.tsx src/features/factory/FactoryPublication.test.tsx src/features/factory/validateDraft.test.ts
pnpm exec playwright test tests/browser/factory-setup.spec.ts
```

The browser test uses bounded API fixtures and does not certify a live model or
MCP call. `cargo test --locked -p octacity-server-factory --test role_profiles`
separately checks that the server accepts an empty typed input plus required Work
Context, and rejects either missing contract. The disposable end-to-end fixture
below remains the execution and isolation qualification.

The stand document regressions cover the configured classification guidance.
Initial installation was Red because it published no rules document; it now
publishes guidance for all eight default fields through the ordinary document
owner and includes its reference in the seed context. Existing-stand recovery was
Red because it never installed missing guidance. It now adds it once, finds
existing operator revisions beyond the first catalog page, and leaves their
content, published pipelines, retained receipts and disabled intake unchanged.

The expiry regression advances the HTTP fixture's document clock to the original
retention deadline. Its catalog hides expired documents, while replay of the same
publication key returns the original resource without renewing retention, matching
the Project document API contract. Red: restart succeeded but the catalog still
contained zero available rules documents. Green: restart publishes a new document
with a new deadline, retries identical bytes and key after a simulated committed
publication's lost response, and finds exactly one available document on the next
restart. The old publication, retained Flow receipt and disabled intake remain
unchanged.

```sh
python3 -m unittest discover -s tools/tests -p test_factory_stand_triage.py
python3 -m unittest discover -s tools/tests -p test_factory_stand_recovery.py
```

The focused expiry Red/Green command was:

```sh
PYTHONPATH=tools:tools/tests python3 -m unittest test_factory_stand_recovery.FactoryStandRecoveryTests.test_resume_restores_expired_classification_guidance_and_retries_one_publication
```

After Green, the recovery, triage, Flow, Source installation, cleanup, stand CLI,
bootstrap client and documentation suites ran 95 tests: 92 passed and three
existing environment-dependent cases were skipped. Architecture and whitespace
checks passed. Documentation-only edits have no executable behavior; the stand
documentation contract tests and whitespace checks validate them.

The Configuration budget regression uses the ordinary editor callback: selecting
another published Flow must update its exact reference and all five automatic
budget limits together, preserve queue settings, and keep manual limits until the
operator explicitly resumes automatic calculation. It also preserves existing
custom ceilings on open. Red: Flow changed but the prior budget remained;
Green: the Flow and limits update atomically, including the 600000 → 660000 ms case.
Affected regression suites passed: 57 unit tests and both Factory browser cases.
TypeScript, ESLint, Prettier and the production Console build also passed.

```sh
pnpm --dir ui exec vitest run src/features/factory/ConfigurationEditor.test.tsx src/features/factory/BudgetSettings.test.tsx src/features/factory/ConfigurationPolicies.test.tsx
```

The separate [ticket delivery qualification](#ticket-delivery-qualification)
covers the post-triage path.

The source-free readiness regression uses the public Configuration readiness
HTTP endpoint. Red: an explicit `source_free_v1` worker with a qualified Agent
reported `blocked / repository_binding_unavailable`. Green: its Agent check is
`ready / compatible` without a checkout binding. The same test keeps a missing
Repository without source-free opt-in and a mismatched Repository blocked, and
blocks the source-free worker when its pool enters drain. The response remains
`no-store`, native write authority remains `unknown`, and no mutation evidence
is added. This checks placement metadata, without running an AI Job or changing
the operator's running stand.

```sh
cargo test --locked -p octacity-server-api-rest --test v1_handlers readiness_qualifies_source_free_workers_without_relaxing_repository_or_agent_checks
```

After Green, the full `v1_handlers` suite passed all 298 tests. Application and
REST library Clippy with all features and warnings denied, architecture checks,
Rust formatting and whitespace validation also passed. Documentation changes
have no executable behavior and use the formatting and whitespace checks.

The completion-contract regressions cover result edits through the ordinary graph
editor and both local and Server validation. Red: reconciling an Issue form changed
the result but retained the completion's old schema; the public application query
returned bare `InvalidInput`, and Console displayed no repair guidance. Green:
the connected completion follows the saved result without changing an unrelated
completion or removing its still-used schema. Local and Server failures identify
the completion format; Console explains how to select the current result and
retains request correlation without repeating the generic application error.
The HTTP validation reproduction against a copy of the stand's published Flow
failed with the result change alone and passed after updating the completion
reference. No publication or AI execution was performed by that reproduction.

```sh
pnpm --dir ui exec vitest run src/features/factory/FlowGraphEditor.test.tsx -t 'updates the connected completion'
pnpm --dir ui exec vitest run src/features/factory/FactoryPublication.test.tsx -t 'completion format mismatch'
cargo test --locked -p octacity-server-application --lib incompatible_completion_contract_retains_actionable_validation_diagnostics
```

The complete Factory Console suite passed 516 tests and the HTTP suite passed 298;
the current manual-authoring application suite passed 27. The broad application
run found an outdated triage owner fixture (1,179 passed, one failed): its manual
Project-document Context no longer matched the supplied template's required Work
task. The fixture now uses that exact admitted task and passed the focused
regression below, with the normal Context verifier unchanged. The full application
suite was not repeated after this fixture-only correction.
The Factory core library suite passed 356 tests. All-feature library Clippy for
Factory core, application and REST, Console ESLint, TypeScript/production bundle
budgets, architecture, Rust/Console formatting and whitespace checks passed.
Documentation-only changes use whitespace checks; they add no executable behavior.

```sh
cargo test --locked -p octacity-server-application --lib triage_eligibility_committed_results_prepare_the_gate_and_only_the_declared_successor
```

The Triage example explicitly attaches the admitted Work task to both reasoning
steps before any Project documents are selected. Its resolver regression uses
published profiles requiring Context `task`, in both profile-bound and step-bound
execution modes, and opens an ordinary editable Flow without an apply node or
implicit Project documents. Before the correction, this returned `invalid_contract`
at `/profiles`; afterwards both modes resolve and retain the selected Issue form.

The example picker now opens the ordinary editor immediately through the read-only
`POST /api/v1/projects/{project}/factory-presets/draft` query. No preliminary
profile/field/admission form is required. The fully bound `/resolve` query remains
available to headless installers. Both use the same template compiler. The
ordinary draft retains unresolved executor settings and report schema slots;
normal publication rejects these until configured. Installed commands replace
shared report references in consumers, typed projections and terminal results,
while keeping edited capture settings through a step rename.

Observed Red/Green at public boundaries:

- Required-task Triage profiles: `/profiles` returned `invalid_contract`; both
  execution modes now retain Work Context without implicit Project documents.
- HTTP draft opening: 404 before the endpoint; all three releases now return a
  schema-valid, `no-store` ordinary draft without mutations or executors.
- Console example selection: the callback was unreachable without preconfiguration;
  now a click opens the common editor, and obsolete responses are ignored.
- Capture and typed report handoff: capture settings and then a typed projection
  were lost before correction; rename, pre-binding edits, downstream schemas and
  projection references now survive command selection.
- Common snapshot source edits: direct input projection was lost when consumers
  declared additional optional inputs; source replacement now preserves consumers.
- Ordered gate: the editor lacked an inclusive choice control, and its displayed
  cutoff was then lost after server JSON key reordering. Both are covered.
- Project default threshold: the opened gate only matched `large`; it now expands
  to `large` plus later Project sizes. Missing defaults leave an unconfigured gate.

```sh
cargo test --locked -p octacity-server-application --lib factory::authoring::factory_presets
cargo test --locked -p octacity-server-api-rest --test v1_handlers factory_presets
cargo test --locked -p octacity-server-factory --lib
pnpm --dir ui exec vitest run src/features/factory/FactoryAuthoring.test.tsx src/features/factory/FactoryExampleFields.test.tsx src/features/factory/FlowGraphEditor.test.tsx src/features/factory/FlowPrimitives.test.tsx src/features/factory/IssueSnapshotEditing.test.tsx src/features/factory/SnapshotFieldSelectors.test.tsx
pnpm --dir ui exec playwright test tests/browser/factory-ticket-delivery.spec.ts
```

Observed Green on macOS ARM64: 30 application preset tests, 356 Factory unit
tests, all 297 REST handler tests, 75 affected Console unit tests and both
browser scenarios. API generation, TypeScript, ESLint, Prettier, Rust formatting,
Clippy (`--all-features --lib -- -D warnings`), architecture checks and the
Console production build passed. The all-handler command was
`cargo test --locked -p octacity-server-api-rest --test v1_handlers`.

The fixture browser test verifies authoring, not a live model, VM execution or PR
publication. The existing native UI journey uses the new common-editor path but
has not been rerun for this correction. A running stand needs rebuilt Server and
Console images from the committed revision to expose this UI.

`factory_manual_authoring` qualifies tasks 5.1–5.4 of
`enable-manual-factory-pipeline-authoring`. It starts the actual Server and Agent
executables against PostgreSQL and S3 and executes ordinary Jobs in separate
Microsandbox VMs. Only the model CLI is a finite protocol peer; it does not own
admission, routing, persistence, compilation or completion.

## Technical prerequisites

- Current Server and Agent executables built from the revision under test.
  Release CI uses the checksummed installed candidates; a local run can select
  current debug binaries explicitly.
- A verified Agent runtime bundle (source-plugin registry and runtime manifests)
  and the pinned Octa release with its runner, Codex plugin and compatibility
  contract. These are technical capabilities, not saved business definitions.
- Qualified Microsandbox, its firmware and an immutable Linux guest image for
  the selected host/guest architecture. The image needs `/bin/sh`, `head`, `wc`
  and `grep`; no repository, model login or preinstalled workflow is needed.
  Use the qualified runtime repair described in
  [backend contracts](backend-contracts.md) when required by the installed MSB.
- Disposable PostgreSQL with permission to create/drop databases. The journey
  creates a unique database and runs the production migrations on normal startup.
- Disposable S3/MinIO with the `octacity-artifacts` bucket and fixture credentials.
- Private writable workspace/state directories and enough free disk for the
  selected Rust build and two bounded guest workspaces. Use the existing backend
  provisioning; do not point at a personal stand's writable directories.

The headless fixture installs a generic worker Build configuration, pool, Project
policy and generic Codex execution capability. No repository is created. It verifies
empty Flow, Factory Configuration, Build and Factory Run collections after this
technical installation and again checks that authoring has not started a Build.
Roles contain reusable generic guidance; assignments belong to the authored
steps. There is no triage preset, bootstrap Build, copied Run, alternate handler,
direct business-row insertion or stage-name resolver.

After loading the runtime catalog, the shared headless/Console setup explicitly
initializes Project policies through
`POST /api/v1/projects/{project}/factory-policies/provision`. It reads the installed
launch/access references from the paginated configuration choices, designates
`manual-ceiling` as the access authority, and imports those exact immutable
references. Installed aliases alone do not authorize configuration publication;
an alias without an explicit Project mapping is rejected as `unmapped_legacy_policy`.
Policy initialization does not create business definitions or start execution.

The setup has a focused regression against the real HTTP API and disposable
PostgreSQL; it checks publication, exact policy pins, replay, and empty business
collections without requiring an Agent or Microsandbox:

```sh
cargo test --locked -p octacity-server --test factory_project_policy_http \
  manual_authoring_setup_can_publish_configuration_from_a_clean_project \
  -- --ignored --nocapture
```

Supply `OCTACITY_POSTGRES_URL` for a disposable administration database as below.
This focused check does not replace the VM execution and isolation journey.

## Run

Build the selected binaries with the ordinary workspace commands. Provision the
backend using the existing release/backend-contract setup, then supply absolute
paths and disposable service endpoints:

```sh
export OCTACITY_MANUAL_SERVER_BINARY=/absolute/checkout/target/debug/octacity-server
export OCTACITY_MANUAL_AGENT_BINARY=/absolute/checkout/target/debug/octacity-agent
export OCTACITY_RELEASE_AGENT_ROOT=/absolute/verified/agent-installation
export OCTACITY_CONTRACT_OCTA_RELEASE_ROOT=/absolute/verified/octa-installation
export OCTACITY_RELEASE_BACKEND=microsandbox # linux-microsandbox on Linux
export OCTACITY_POSTGRES_URL=postgres://fixture:fixture@127.0.0.1:15432/postgres
export OCTACITY_MINIO_ENDPOINT=http://127.0.0.1:19000
export OCTACITY_MINIO_ACCESS_KEY=fixture
export OCTACITY_MINIO_SECRET_KEY=fixture-secret
export OCTACITY_CONTRACT_MICROSANDBOX_WORK_ROOT=/absolute/disposable/work
export OCTACITY_CONTRACT_MICROSANDBOX_STATE_ROOT=/absolute/disposable/state
export OCTACITY_CONTRACT_MICROSANDBOX_EXECUTABLE=/absolute/runtime/bin/msb
export OCTACITY_CONTRACT_MICROSANDBOX_LIBKRUNFW=/absolute/runtime/lib/libkrunfw.so
export OCTACITY_CONTRACT_MICROSANDBOX_ENVIRONMENT_IDENTITY=qualified-guest-v1
export OCTACITY_CONTRACT_MICROSANDBOX_IMAGE=registry.example/qualified-guest@sha256:...
export OCTACITY_CONTRACT_WORKSPACE_BYTES=1073741824
# Set MSB_AGENTD_PATH to the qualified guest agent when using a repaired runtime.
CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=2 cargo test --locked \
  -p octacity-release-harness --test factory_manual_authoring \
  clean_project_authors_and_executes_two_isolated_agents_without_a_business_preset \
  -- --ignored --exact --nocapture
```

The firmware path must match the host installation (`.dylib` on macOS). The
credentials above are examples for disposable services, never provider keys.
The model peer receives only a private test credential and has no network access.
An explicitly selected journey fails if a prerequisite is absent; it never
silently skips. The existing release vertical-slice action runs it for the two
Microsandbox backends and propagates a failure to the release gate. Its services,
runtime and checked release installations are reused; no second stand is created.

## Assertions and evidence

All documents, Roles/Profiles, bounded schemas, gates, Flow, Configuration and
manual Work are authored through real management HTTP routes. Project document
reads verify exact contents. The two gates explicitly project the accepted
assessment summary and choose the classification route. The finite assessment
retains duplicate search as `not_requested`; it claims no verified search or
reproduction evidence. Components and priorities come from selected Project
documents rather than a second constructor vocabulary.

The model process checks its actual VM input: both steps receive the original
ticket and process criteria; only assessment receives Project goals; only
classification receives component/priority guidance and the accepted summary.
Classification rejects the predecessor's private investigation canary and its
unselected result fields. The source anchor contains no checkout or hidden
bootstrap files, and the explicit MCP configuration is empty.

Public diagnostics must retain four exact node results, two different ordinary
Build/Job identities and separate task, input and Context identities, even though
both agents use the same model. Builds remain explicitly source-free, with no
fabricated repository or revision. Server restart must preserve the terminal
state and exact Work, call, result and Build-link records.

Set `OCTACITY_RELEASE_EVIDENCE_DIR` to an existing private evidence directory to
retain `manual-authoring.json`: backend, selected Server/Agent binary SHA-256 and
public records verified after restart. Release CI supplies this directory and
includes it in its existing evidence artifact.

Successful runs remove their private scenario directory and database. A failed
run retains an `om-*` directory under the evidence directory (or next to the work
root when no evidence directory is supplied) and its unique database for diagnosis; process children stop on drop. Treat retained files as
private test evidence. The caller owns cleanup of disposable services and failed
databases/directories. Do not reuse or delete a personal stand as cleanup.

Before asserting that an ordinary Build failed, the journey saves
`om-*/failed-build-<build-id>/` beneath that private evidence directory. Collection
also runs before accepting a completed Factory Run. The folder contains
`build.json`, `attempt.json`, all pages of each Job's events merged into
`job-<job-id>-events.json`, Artifact metadata in `artifacts.json`, and the exact
`codex-run-result.json` and `codex-run-trace.ndjson` bodies downloaded through the
ordinary Artifact API. Files have mode `0600` and the folder has mode `0700`.
Existing CI evidence upload includes this folder before disposable services are
removed; no separate workflow setting is required.

When the Server reports `stopped`, the unattended journey saves the Run version,
state, active nodes and retained failure diagnostics in
`om-*/manual-run-failure.json` before collecting available failed Build evidence.
This order applies both before the recovery checkpoint and during completion
polling. An unavailable Build endpoint or an exhausted deadline preserves the
observed Run reason. A polling deadline saves the last observed Run in the same
file. An existing complete copy of that snapshot counts as saved. An incomplete
or different file still produces a diagnostic write warning.
The panic gives the evidence directory without printing the Run body or its
operator inputs.

Collection keeps available Codex outputs when Attempt/events or another output
is unavailable. `collection-error.json` records unavailable sources with bounded
error categories; the original Build assertion still fails. Each HTTP read has a
five-second timeout and a 4 MiB response ceiling matching this journey's
single-output limit. Private bodies and signed download URLs are not printed in
the panic, and download URLs are not saved in the diagnostic error file.

The collector can be checked without the native release prerequisites:

```sh
CARGO_INCREMENTAL=0 cargo test --locked -p octacity-release-harness \
  --test factory_manual_authoring failed_build_diagnostics_
```

These HTTP/file regressions verify preservation before the original assertion,
multi-page events, private file modes, exact output bytes, partial availability
and an oversized output. They do not qualify or repair a native runtime failure;
the retained diagnostics from the next qualified run identify that failure.

The [Linux Microsandbox run on 2026-11-16](https://github.com/OctaHive/OctaCity/actions/runs/43843141392/job/133216713348)
retained `invalid Codex stdout stream`, an empty trace and an unpublished
`codex-run-result`. Its exact `finite-model` bytes matched the checked-in manual
peer. The pinned Octa plugin supplies `--cd=<workspace>/scratch` and
`--add-dir=<workspace>/output`; the peer previously rejected that argv before
emitting events (exit 64), which the plugin then reported as an invalid stream.

The peer now accepts that exact directory pair, requires existing non-symlink
directories and rejects other paths, incomplete pairs and unknown options before
emitting events. Model/result checks and isolated source checks remain in place.
This changes the finite test process, not native execution or permission policy.
The public process regression is:

```sh
python3 -m unittest discover -s tools/tests -p test_manual_factory_model.py
```

The new workspace invocation failed with exit 64 before the correction (Red),
then completed with valid ordered JSON events (Green); all **8** process tests
passed. The same old/new peer comparison also passed on the pinned Linux ARM64
Alpine image as user `65532:65532`, with a read-only filesystem and networking
disabled. This isolates the reported CLI mismatch; the complete Linux
Microsandbox release journey must still be rerun in CI on the corrected revision.

Run the same process suite inside a Delivery guest even when its checkout is
mounted at `/workspace/source`. Each Python test passes a private temporary
source directory to the model fixture via `--fixture-source-root`. The regression
checks that a source-free invocation succeeds with a checkout present and still
rejects an unexpected file in its assigned source directory. The release harness
uses the ordinary CLI invocation, which checks the real `/workspace/source`
projection for absent or explicitly selected read-only files.

The first case qualifies headless authoring and isolated execution. The packaged
Console and recovery cases are described below. Additional compatibility matrices
retain their separate tasks. A finite peer does not qualify real-model quality,
provider delivery or production credentials.

## Packaged Console journey

The `packaged_console_authors_and_executes_two_isolated_agents_from_empty_project`
case runs the same production Server/Agent owners through the checksummed Console
and its packaged nginx routing. It creates a fresh database and Project for each
locale (`en`, then `ru`), uses a 390-pixel viewport and keyboard controls, and
creates the Project documents, agents, profiles, graph, conditional routes,
pipeline goals/criteria, Configuration and admitted Work through ordinary UI.
No browser route is intercepted and no business definition is seeded.

In addition to the headless prerequisites, provide matching packaged products,
the installed Playwright browser and nginx:

```sh
export OCTACITY_RELEASE_SERVER_ROOT=/absolute/verified/server
export OCTACITY_MANUAL_SERVER_BINARY="$OCTACITY_RELEASE_SERVER_ROOT/bin/octacity-server"
export OCTACITY_RELEASE_CONSOLE_ROOT=/absolute/verified/console
export OCTACITY_RELEASE_UI_ROOT=/absolute/checkout/ui
export OCTACITY_RELEASE_NGINX=/absolute/nginx
# Optional when nginx's standard MIME path differs from the packaged default:
export OCTACITY_RELEASE_NGINX_MIME=/absolute/nginx/mime.types
cargo test --locked -p octacity-release-harness --test factory_manual_authoring \
  packaged_console_authors_and_executes_two_isolated_agents_from_empty_project \
  -- --ignored --exact --nocapture
```

`OCTACITY_RELEASE_AUTHORING_LOCALE=en` or `ru` selects one locale for focused
feedback; omit it for qualification of both. UI dependencies and Playwright must
be installed in `OCTACITY_RELEASE_UI_ROOT`. The Server binary must be the one in
the selected verified Server package, rather than another local build.

The Console case adds one technical read-only Repository and matching worker
capability. A test-owned Git transport rewrites its HTTPS locator to a disposable
local mirror using the unchanged, verified SourceGit executable. This qualifies
exact source selection and isolated materialization, not remote Git connectivity.
The operator declares that source in the graph and connects only `README.md` at
its exact revision to classification. Assessment explicitly has no code. The
finite process checks the actual VM filesystem: the selected file is read-only,
the assessment source anchor is empty, and neither step receives Git metadata or
unselected files. Work itself retains its repository-free Project/input subject.

Both reasoning steps explicitly select **Task from admitted Work**. This uses
`context_binding.work_task` with a logical input name; it does not add Artifact
metadata to the model's data/result schemas. The existing input owner pins only
the admitted task reference before creating the Node Attempt. Restore checks it
against the original Work. Definitions and inputs without the optional selection
keep their historical wire form. Literal/projected Task Context remains supported.
For steps that need the same Work's acceptance document, also enable
**Acceptance criteria from admitted Work**. It binds the frozen acceptance
reference alongside the original task and does not modify the step's input
schema or the results received from earlier steps. For a manual Issue launch,
that document comes from the Issue's acceptance criteria at admission.
Selecting a document under multiple aliases preserves those aliases in Context;
the native task inventory contains each immutable document once and excludes the
primary task from its own specification list.

The journey also verifies refusal before publication when a native step has a
reference document named `task` but lacks actual Task Context. Exact document
previews and duplicate-name criteria choices do not read or persist bodies until
requested. Retained completion, call, Work and Build records are verified through
REST and compared after Server restart; private structured results are read through
the existing authorized Artifact download operation. Locale-specific evidence is
written as `manual-console-en.json` and `manual-console-ru.json`; the headless
report keeps its existing `manual-authoring.json` name.

A deterministic gate must explicitly select its result data as well as its
predicate and routes. For an unchanged bounded result, enable **Choose result
data** and select the root path; for a summary, choose only that field. New Flow
publication rejects a declarative gate with no mapping for a reachable outcome,
while parsing and viewing historical predicate-only programs remains supported.
This does not introduce an automatic payload/context handoff.

For an offline Microsandbox guest imported from an archive, register the full
immutable image reference used by `OCTACITY_CONTRACT_MICROSANDBOX_IMAGE` in the
disposable cache. A tag for the same image is a different cache lookup. For example,
with the private MSB home configured for this test environment:

```sh
msb image load --input /absolute/qualified-guest.tar \
  --tag "$OCTACITY_CONTRACT_MICROSANDBOX_IMAGE"
```

### Unrelated CI analysis through Console

`packaged_console_analyzes_ci_reports_and_starts_an_independent_snapshot_consumer`
extends the same packaged journey with three phases: publish five custom scalar
fields, author/launch the CI pipeline, then inspect saved assessments and author
an independent snapshot consumer. All business mutations use actual Console
controls. Test-side HTTP requests only observe them. Technical setup installs one
retained-report command, the existing finite HTTPS Decision Signal peer, a finite
model process and the guarded local field writer. No Flow, Configuration, Role,
Profile, field catalog or Issue is prepared through test-side API mutations.

Use the packaged prerequisites above and set `OCTACITY_FACTORY_PILOT_CLI` to the
reviewed Linux executable built from `fixtures/factory/pilot-cli.rs`. The qualified
guest must provide its pinned Node path. The peer renders the selected report
inputs; it does not write Issue fields or substitute for Server/Agent execution.

```sh
cargo test --locked -p octacity-release-harness --test factory_manual_authoring \
  packaged_console_analyzes_ci_reports_and_starts_an_independent_snapshot_consumer \
  -- --ignored --exact --nocapture
```

The report cases are passed, failed and absent. A failed test report is valid
input for analysis; an absent report cannot run the analyst or save fields. The
Signal fixture receives only the selected public Boolean and uses its existing
shadow baseline route. Its credential and the raw CI-log canary stay outside the
agent's input. The browser reopens the generated field form and renames its
step/result before publication, checks exact pipeline attribution and launches
the independent consumer from each classified Issue. The snapshots retain the
five scalar values and producing provenance. Source-free Command results are
verified against the signed Build/Job source mode: no repository, repository
version or source revision is invented. Repository-backed commands still match
their exact selected resource. `manual-ci-analysis.json` records
the same persisted assessments/snapshots after Server restart. This finite peer
checks composition and isolation; it does not qualify real provider quality.

## Three-step isolation and resources

Two additional headless journeys author an unrelated bulletin workflow:
**compose → translate → audit**. They reuse the same ordinary HTTP, PostgreSQL,
Artifact, Server, Agent and Microsandbox owners:

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  CARGO_BUILD_JOBS=2 cargo test --locked -p octacity-release-harness \
  --test factory_manual_authoring unrelated_three_step \
  -- --ignored --nocapture --test-threads=1
```

`unrelated_three_step_repository_free_workflow_retains_only_selected_inputs`
creates no Repository. All three steps use the same Role/Profile and model,
but separate ordinary Builds, Jobs, input identities and Context manifests.
Each step explicitly selects the admitted task, completion criteria and just
its own Project document. The next step receives only the selected scalar
caption or translation. Private result fields, investigation messages and
an unselected Project document have distinct canaries which must be absent.

`unrelated_three_step_workflow_isolates_repositories_a_b_and_no_code` declares
repositories A/B with different exact revisions. Compose has no code;
translate receives only read-only `README.md` from A; audit receives only
read-only `README.md` from B. Both repositories also contain an unselected
file. The finite guest checks the actual mounted content, its read-only mode,
and absence of every other source entry, including Git metadata. Work remains
a repository-free Project/input subject throughout.

The A/B source setup also publishes an independent Project policy edit before
installing either repository. Technical installation retains the exact version
returned by each policy publication for its next `If-Match`; repository counts
are never used as policy versions.

The verified SourceGit executable is copied unchanged with a private transport
observer. The repository-free journey must record no Git invocation. The A/B
journey uses the real SourceGit process and test-owned local transport rewrites;
it qualifies isolation and exact materialization, not remote Git connectivity.

The finite guest also puts copies of its actual protected execution package
and node envelope into its ordinary private trace Artifact. Through authorized
Artifact download, the test validates the package, compares its Context identity
and digest to the retained call, and checks exact document IDs/digests/sizes,
selected payload, original Work task and predecessor result references against
the public journal. These are test probes, not model evidence or a new input
owner. They grant no verified fact or delivery authority. Existing diagnostics
do not expose protected execution documents.

Before valid publication, both validate and publish routes must reject an
unsupported network grant and a result source naming a foreign Run. The A/B
case additionally rejects an undeclared source, broader read scope, write
access and an accepted-candidate reference from A used for B. Rejected drafts
must create no Flow, Run or Build. Completed reasoning results must create no
candidate, verification evidence or delivery record implicitly.

The exact retained records and input probes are compared after Server restart.
With `OCTACITY_RELEASE_EVIDENCE_DIR`, these cases write distinct
`manual-isolation-no-code.json` and `manual-isolation-a-b.json` reports alongside
the existing headless and Console reports. Keep these artifacts private. Both
Microsandbox release jobs run the headless baseline and both isolation cases;
failure of any selected case fails the gate. Recovery is described below;
compatibility matrices remain a separate qualification task.

## Recovery and delivery truth

The recovery journey authors the bulletin Flow with an ordinary HumanGate
between compose and translate. It waits for compose's accepted result and the
gate, verifies that only one invocation/Build exists, then publishes later
same-name task, criteria, glossary and checklist documents. These are new
immutable publications, not edits to the selected Artifacts or an inferred
document version chain.

The Server and idle Agent processes stop and restart with their existing durable
state. The Agent's normal coordinator transport retries are finite; the fixture
restarts its process after Server readiness, without changing that policy. Before
resuming, the management API must return the exact accepted predecessor records.
Only the explicitly declared successors run. Their private guest probes must
retain the original task, criteria, selected documents, projected scalar inputs
and provenance, reject later-document/private canaries, and create no Git calls.
The completed history contains four node results including the gate and exactly
three ordinary reasoning Builds/Jobs. It is checked again after another Server
restart.

For Flow/Configuration publication and the gate response, a bounded transparent
TCP relay forwards the actual HTTP request to the normal Server, consumes its
successful committed response, and closes without returning it to the client.
The test requires a real client transport failure before replaying the original
body, idempotency key and precondition. Publication retains one Flow and one
Configuration, and response replay cannot create another logical successor.
No handler, transaction, journal or workflow outcome is replaced by the relay.

```sh
cargo test --locked -p octacity-release-harness --test factory_manual_authoring \
  manual_workflow_recovers_after_accepted_result_with_original_documents_once \
  -- --ignored --exact --nocapture
cargo test --locked -p octacity-server --test factory_work_source_pilot \
  'postgres::recovery::' -- --ignored --nocapture --test-threads=1
```

The second command uses the existing configured trusted-action, Source,
integration grant, hosted Reporter, PostgreSQL outbox and process-adapter owners.
Only the provider protocol peer is finite. Its tests reconstruct the store and
Reporter worker and read delivery diagnostics through fresh normal Server HTTP
instances. Pending delivery, an applied write with a lost reply, a revoked Project
write grant, permanent provider failure, retry exhaustion and original deadline
expiry remain separate from the accepted action result. Recovery must preserve
Work/Flow and operation identity, perform at most one native write after the lost
reply, perform no provider call after revocation/deadline expiry, and never
restart terminal delivery. The read-only API must expose pending, delivered and
failed states truthfully as one logical effect.

The revoked/expired cases first retain a retryable pending delivery. After
reconstructing the store, they revoke writer access or advance beyond the
original deadline, restore a responsive provider peer and resume with monotonic
time. The provider request log must remain unchanged during that recovery,
while the operation identity and accepted Work/Flow remain exact.

These provider tests qualify the common protocol/ownership boundary, not live
GitHub authentication or the native GitHub adapter. The physical recovery case
qualifies macOS ARM64 with Linux ARM64 Microsandbox guests; Linux host execution
is selected by the corresponding release gate, not claimed by a local macOS run.
Both Microsandbox release jobs select the physical recovery case and durable
Reporter cases and propagate their failures. `OCTACITY_RELEASE_EVIDENCE_DIR`
retains `manual-recovery.json` alongside the isolation reports. Compatibility
qualification is described below.

## Ticket delivery qualification

### Ordinary-stand UI authoring

`tools/tests/test_factory_stand_native.py::test_console_authors_triage_and_delivery_without_api_pipeline_preparation`
uses the normal installer with `--no-example-pipeline`. It asserts an empty
Factory Flow/Configuration/Run catalog, then runs
`ui/tests/released/issue-delivery-authoring.spec.ts` against the packaged Console.
The browser creates Project fields and a triage agent result with **Fill Issue
fields**, then publishes both Flows/Configurations and creates a manual Issue.
It authors no semantic field roles, duplicate result schema, field mapper or
separate apply node. It executes triage, checks the guarded save receipt and
Issue attribution, opens Delivery v2, selects direct Issue fields and reviews
its scheduling/risk conversions before starting it without a predecessor selector.
The admitted snapshot and policy references remain frozen for that execution.
Completion requires protected authoring, implementation, review, mandatory validation and a
confirmed trusted publication outcome. Test-side HTTP is read-only; it prepares
neither pipeline nor gates/admission/configurations.

Task 12.5 extends this same journey with two Delivery Runs of one published
Configuration. The Console configures manual Profile choices before protected
test authoring and implementation, plus two active Run slots. A is admitted before a compatible internal verifier rebuild;
B is admitted afterwards without editing/reselecting/publishing the pipeline.
B executes the rebuilt baseline verifier, waits before implementation and is
cancelled before PR publication.
A resumes after the installation restart and executes its original deferred
verifier, then waits before implementation.
Read-only `calls` checks compare exact tools, task digests and Build references,
and both Runs keep the same published Configuration. A separate installer fixture
changes the reviewed verification timeout from 60 to 50 seconds. The Console
previews/cancels/reopens/applies that incompatible transition, then publishes
ordinary Flow and Configuration version 2. Preview and application create no
Run, publication or Issue mutation; A retains its original call and snapshot.
Only then does A resume implementation and complete the one protected Delivery/PR
qualification, including its original deferred candidate verifier. The extra Run
cannot reach publication while awaiting its manual choice. The driver observes
the bounded Profile journal before opening its UI; it does not assume a page
opened earlier automatically refreshes later journal entries.

The tooling fixture lives in the existing native stand test module and delegates
to `install_test_commands` and the normal atomic installation update/preflight.
It rebuilds the installed verifier program, not a second harness, a mocked
Server or a new image-selection API. Earlier exact native programs remain in the
catalog. The driver supplies its disposable root and Compose project to the
browser; never point that test adapter at an operator's retained stand. Native
inputs and one authorized draft-PR target are still the prerequisites below.

For the actual task 12.5 execution and ABI Red/Green evidence, see
[the qualification report](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-12.5.md).
The first ordinary-stand attempt admitted both Runs of the unchanged
Configuration but exposed a runner ABI mismatch before inference. The pinned
official Node/Trixie base now runs the same packaged executable and returns its
declared capabilities. The report distinguishes that focused check from the
full old-Run/incompatible-adoption/PR journey.

The complete task 12.5 journey passed on macOS ARM64 in 548.233 seconds including
ordinary stand setup and cleanup. It verified A/B execution from the same
Configuration, explicit C adoption through both versioned publications, the old
deferred verifier after C, preserved Issue fields/snapshot and one confirmed
[test draft PR](https://github.com/OctaHive/OctaCity/pull/9). Complete Red/Green,
exact artifacts and unavailable platform checks are in the report.

Before the native journey, qualify the packaged Linux ARM64 Octa runner against
the actual built UI/Delivery base. This invokes its dynamic loader, using no
network and a read-only release mount, rather than asserting a distribution name
or changing the released binary:

```sh
OCTACITY_TEST_DELIVERY_UI_IMAGE=local.octacity/ui-verification:content-<digest> \
  OCTACITY_CONTRACT_OCTA_RELEASE_ROOT=/absolute/verified/native/octa \
  PYTHONPATH=tools:tools/tests python3 -m unittest \
  test_factory_delivery_ui.FactoryDeliveryUIBuildTests.test_ui_guest_runs_the_packaged_octa_runner
```

Set `OCTACITY_TEST_FACTORY_STAND_UI_INPUT` to a private JSON installation-input file
with `native_installation`, `source_tree`, `server_image`, `gateway_image`,
`github_token_file`, `source_repository`, `source_revision`,
`delivery_write_directory`, `delivery_file`, `delivery_target_branch` and
`delivery_token_file`. Use current verified images/native assets, an exact
source revision equal to the current target-branch tip, an unused file inside the
approved write directory,
and an explicitly selected test publication target/credential. Credentials stay
in their selected files and normal private installation owners. The target gets
a real draft PR. Publication rejects an advanced target branch; choose the new
exact revision and rerun the full checks rather than bypassing the frozen base.
The test owns a unique Compose project and volumes, but the
ordinary gateway port must be free. Cleanup resets only that disposable root and
its own volumes and restores previous local image tags.
Evidence collection errors (including disk exhaustion and Docker log timeouts)
do not skip reset or image-tag restoration. Every cleanup operation is attempted
even if another one fails. If the journey has already failed, secondary errors
are attached to that original exception; otherwise evidence/cleanup errors fail
the test as an exception group. These paths have an ordinary unit regression in
`tools/tests/test_factory_stand_native_cleanup.py`, requiring no credentials,
running Docker services or remote publication. Its mocked native temporary directory
is rooted in the test-owned host temporary directory, not the native journey's
macOS `/tmp` socket location. The budget-upgrade unit case similarly supplies
catalog bytes at the private-reader boundary; POSIX ownership validation has its
own tests. Both unit cases run on Windows rather than being skipped. Fault
injection with unavailable POSIX ownership and `/tmp` reproduced seven failures
before these corrections and none afterwards.

```sh
python3 -m unittest discover -s tools/tests -p test_factory_delivery_setup.py
python3 -m unittest discover -s tools/tests -p test_factory_stand_native_cleanup.py
```

Preserve `ui/test-results` with the optional private `evidence_directory` selected
in the input file. The browser writes `delivery-records.json` before final
assertions, then `confirmed-delivery.json` on success. These private files retain
the Run, applied field-save receipt and invocation attribution, admitted snapshot,
exact Configuration and launch/access policy pins, separate Build identities,
mandatory completion records and confirmed PR URL. The files survive when the
selected reporter discards in-memory attachments.
The publication result is explicitly configured through **Show on Issue → Pull
request**, and the journey requires the confirmed link in Issue Overview.

```sh
OCTACITY_TEST_FACTORY_STAND_UI_INPUT=/absolute/private/ui-input.json \
  python3 -m unittest tools.tests.test_factory_stand_native.FactoryStandNativeTests.test_console_authors_triage_and_delivery_without_api_pipeline_preparation
```

The historical tasks 7.1–7.5 below establish packaged execution and material
behavior from harness-authored definitions; they do not establish full UI
pipeline authoring. Section 8's report records the earlier explicit-apply journey;
[task 10.10](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-10.10.md)
qualifies the current selected-field path, applied receipts, frozen policy pins,
independent native Builds and actual draft PR without a user-authored apply node.


For new Issue-based consumers, use the
[snapshot stand checklist](../operations/local-stand.md#qualify-issue-snapshot-delivery)
and the [current authoring walkthrough](../operations/factory-pipeline-authoring.md#author-ticket-delivery).
Tasks [7.1](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-7.1.md)
and [7.2](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-7.2.md)
qualified triage application, independent snapshot delivery, manual classification
and replacement triage through real packaged Jobs and a disposable HTTPS/Git
peer. They reuse one delivery Configuration without a predecessor selector and
retain exact source attribution across publication/restart. The complete
selected Issue-/Project-document/comment packaged journey, scoped native Jobs,
owner guards and fresh producer-result control passed in
[7.5](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-7.5.md).
Its environment/commands are documented in
[packaged material snapshots](backend-contracts.md#packaged-issue-material-snapshots).
The broader API/Console regressions and actual limits are recorded in
[7.3](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-7.3.md).

The hermetic retained-snapshot verifier runs without the packaged services:
`cargo test --locked -p octacity-release-harness --test factory_pilot workflow_issue_snapshot::tests`.
Its typed pipeline attribution includes the required `origin.form` digest,
distinct from both the assessment record and the save receipt. Keep this fixture
aligned with the current attribution contract; do not make the production form
pin optional to accommodate old test data. The exact assessment/Work control must
pass, while receipt-record and unrelated-Work substitutions must fail their
respective provenance checks.

With those journeys' qualified packaged installation, distinct pinned CLI
executables and disposable PostgreSQL/MinIO (`octacity-artifacts` provisioned), run:

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-release-harness --test factory_pilot \
  packaged_issue_classification_delivers_from_its_snapshot_without_a_predecessor \
  -- --ignored --exact --nocapture
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-release-harness --test factory_pilot \
  packaged_delivery_reuses_one_configuration_for_manual_and_replacement_triage \
  -- --ignored --exact --nocapture
```

Required environment and retained proof details are in
[packaged classified Issue delivery](backend-contracts.md#packaged-classified-issue-delivery)
and [reuse qualification](backend-contracts.md#packaged-reuse-of-one-issue-snapshot-delivery).
Do not count an ignored default run or a resolved draft as native execution.

The rest of this section records historical producer-result and protected-test
qualification. Those published Runs keep their original input mode and bytes.
Use the [operator walkthrough](../operations/factory-pipeline-authoring.md#author-ticket-delivery)
to publish a Flow assembled from an empty graph. On the disposable macOS ARM64
stand, the published Configuration admitted a manual Issue with its exact
earlier triage Run. The Issue showed its selected Project specification,
independent review and confirmed test PR. Automatic intake and Reporter effects
were disabled for that trial.

Run the Console authoring and Issue outcome regressions with
`pnpm exec playwright test tests/browser/factory-ticket-delivery.spec.ts tests/browser/issue-outcomes.spec.ts`
from `ui`. They exercise the operator path with fixture responses.
Run `cargo test --locked -p octacity-server-application --lib ticket_delivery`
to check Flow publication, policy and input validation, and lifecycle behavior.

For the packaged journeys, reuse the checksummed Server, Agent and Octa
installations, qualified Microsandbox and disposable services described above.
The pilot additionally needs the pinned Git executable
(`OCTACITY_CONTRACT_GIT_EXECUTABLE`), the finite model programs
(`OCTACITY_FACTORY_PILOT_CLI` and `OCTACITY_FACTORY_VERIFIER_CLI`) and the
verified GitHub adapter executable (`OCTACITY_FACTORY_GITHUB_PLUGIN`).
Select the pilot programs from the release harness fixtures and use the
qualified guest with its configured Node executable. The pilot uses a
local HTTPS/Git forge and creates its own database. Run the cases serially
when they share the same guest runtime state:

```sh
for test in \
  packaged_delivery_recovers_the_accepted_real_review_after_server_restart \
  packaged_matching_ticket_waits_for_approved_requirements \
  packaged_large_ticket_delivers_the_reviewed_specification \
  packaged_unreproduced_defect_stops_before_test_authoring \
  packaged_review_findings_stop_delivery_after_one_rework
do
  cargo test --locked -p octacity-release-harness --test factory_pilot \
    "$test" -- --ignored --exact --nocapture || exit
done
```

The separate automatic intake case uses the packaged Console proxy settings
above, a private `OCTACITY_RELEASE_EVIDENCE_DIR` and the verified adapter as
`OCTACITY_RELEASE_GITHUB_BINARY`. It tests admission and data handoff with
a deterministic Flow. The pilot above covers ordinary Agent/Build execution
and actual PR publication against the fixture.

```sh
cargo test --locked -p octacity-release-harness --test release_vertical_slice \
  packaged_downstream_source_waits_for_separate_enablement_and_binds_exact_triage \
  -- --ignored --exact --nocapture
```

The qualification on macOS ARM64 observed these Red and Green results:

| Case | Red | Green |
| --- | --- | --- |
| Small ticket and PR recovery | The graph ended at `finished`. | The graph reached `delivered_for_review` and recovered the original PR URL after losing the creation response and restarting the Server. The forge received one creation request. |
| Matching requirements policy | The Run ended before asking for approval. | The original pending request gated private test authoring, and the approved Run delivered. |
| Large ticket | Requirements review began before the specification was captured. | All four OpenSpec files were captured before approval and survived into the published branch. |
| Non-reproduction | An unresolved defect reached test authoring. | An ordinary command checked the admitted revision and retained `cannot_reproduce` before test authoring. |
| Bounded rework | The negative review ended after the first implementation. | A new candidate used the retained remediation and received fresh checks. The second rejection waited for an operator. |
| Separate automatic intake | The downstream Run lacked the immutable triage input. | The exact accepted result passed to the separately enabled downstream input, with one admission retained after restart. |

Use the test PR link to inspect the published revision. A live operator merges
in the forge under the repository's branch rules.

### Regression checks

Run the portable Rust checks from the repository root. The release harness
also has opt-in packaged tests, including the protected test case below.

```sh
cargo test --locked -p octacity-server-application --lib
cargo test --locked -p octacity-server-application --test manual_trigger
cargo test --locked -p octacity-server --lib
cargo test --locked -p octacity-server-factory -p octacity-protocol \
  -p octacity-delivery-protocol -p octacity-work-source-protocol \
  -p octacity-github -p octacity-server-delivery -p octacity-server-work-source
cargo test --locked -p octacity-release-harness --test release_vertical_slice \
  packaged_triage_prepares_raw_unlabeled_input_without_a_canonical_card \
  -- --ignored --exact --nocapture
cargo test --locked -p octacity-release-harness --test release_vertical_slice \
  packaged_factory_source_admission_retains_canonical_issue_and_configured_status \
  -- --ignored --exact --nocapture
cargo test --locked -p octacity-release-harness --test factory_pilot \
  packaged_protected_author_precedes_real_coder_capture_without_private_context \
  -- --ignored --exact --nocapture
```

The protected test case runs on the same qualified Agent and guest used by the
Delivery pilot. It verifies that the real implementation capture follows the
protected test author and receives only its approved inputs.

For the two-profile triage regression, use the
[native Agent prerequisites](../operations/factory.md#qualify-project-policies-with-the-native-agent).
Stage the Agent with the local-stand Codex fixture and use the image manifest
digest reported by Microsandbox for the archive. The finite model peer runs
through native Codex, the installed MCP readers and ordinary Agent Builds.

```sh
OCTACITY_TEST_PACKAGED_TRIAGE=1 python3 -m unittest -v \
  tools.tests.test_factory_triage_pipeline.PackagedTriagePipelineTests.test_source_invokes_both_reviewed_profiles_with_native_mcp_evidence
```

For the browser suite, use `pnpm test:browser` from `ui`. The manual Delivery
test initially reached the default timeout while publishing and opening the
Issue. Giving that journey a dedicated timeout let both publications and the
Issue launch assertions complete. The desktop Project screenshots on macOS
were updated after verifying the Factory settings entry against the Linux
references. Both locales passed again in the full browser suite.

### Native Tester and verification launch modes

On 8 November 2026, the full **Ticket delivery · v1** example was also assembled
and published through Console against the current native macOS Server and real
PostgreSQL/S3, using an isolated copy of the qualification installation. No
reproduction command was installed or selected, and no test pack, manual manifest
or check script was supplied to the editor. The selected Tester author and
baseline/candidate commands provide the protected-test path. Specification and
implementation source scopes and reviewed-candidate consumers were selected
explicitly in the UI.

Flow `5b5cc244-13d8-4421-aeca-a980bbe39fad` v1 passed authoritative validation and
publication. Its launch Configuration `c8f7c203-c97f-440d-9cf3-3b4f156f0286` v1
also passed validation and publication through Console and remained disabled.
This check qualifies assembly and publication, without a new model execution or
PR. The execution qualification for both verification modes is recorded below.

The standard stand installs the test author and the scoped validation Tester
with a separate single-slot validation Agent. The current Console offers
**Verification analysis → Without AI analysis** or a bound **Tester** step.
Factory dispatches the mandatory verification Build in both cases. A bound
Tester starts after its result is retained and reads `verify_candidate` with
`action: status`; its prose cannot override the runner verdict. One active
Flow slot is sufficient. Changing analysis selection does not publish a new
test suite. The execution records below describe the earlier tool-triggered
launch behavior; the mandatory-dispatch regression is recorded separately.
Upload supplementary checks
in the test-author step and freeze their explicit shell entrypoints or
Octafile tasks before publishing the Flow.

The Microsandbox scoped Tester reserves two vCPUs in its signed Job: one
for the model and one for its private reader. Its ordinary Build Configuration
must allocate both vCPUs; raising permission ceilings alone does not allocate
resources. Its installed Runtime, Profile, enclosing Flow, Project access profile
and Agent ceiling must cover
that allocation. The direct verifier and other AI steps keep their own
allocations; the separately registered verification Agent remains single-slot.

For a bounded smoke ticket, request a new file under a permitted source path,
state its exact contents in the original acceptance, and retain the original
triage Run at manual launch. Verify the following through Run details and
the Issue outcome cards:

- Tester publishes the protected handoff before Coder starts. The baseline
  retains an expected behavioral failure, rather than a setup error.
- Coder captures a candidate and a separate Reviewer inspects that revision.
  Reviewer reports the exact frozen node input identity, candidate revision
  and candidate digest. The input identity is the top-level `input_digest` in
  the task envelope, not the Context or role-package digest. Its `findings`
  contain actionable defects only;
  uncertainty remains an indeterminate quality judgment.
- In the verification step, choose **Accepted candidate from another step**,
  its implementation step and the accepted outcome as the step code revision.
  A base-revision checkout cannot carry a candidate-bound Context. The trusted
  publication step also selects that accepted candidate as its read-only
  resource when consuming the bundle and manifest; **No code** deliberately
  carries no repository authority.
- Candidate verification starts after accepted review and consumes the same
  protected handoff digest as the baseline. The scoped mode uses a separate
  ordinary Build and returns only the bounded runner verdict to Tester.
- The trusted publication step records a confirmed draft PR receipt. The
  Issue's PR link belongs to this exact Run and reviewed candidate. No merge
  or external Issue Reporter action is required for this check.

The macOS ARM64 standard stand qualified both modes on 8 November 2026 with
real model calls, native Microsandbox Jobs and GitHub draft publication:

| Mode | Flow | Completed Run | Confirmed draft PR |
| --- | --- | --- | --- |
| CI/CD Build | v40 | `26b8f939-9e4e-4b14-9bdd-db4eb61928d1` | [#4](https://github.com/OctaHive/OctaCity/pull/4) |
| Scoped Tester | v44 | `1744f85a-47c2-4ab8-bf86-0fdf696104b2` | [#5](https://github.com/OctaHive/OctaCity/pull/5) |

Both Runs retained the expected-failure baseline and the same original
protected handoff at candidate verification, accepted independent review,
confirmed publication and the exact PR card on the Issue. GitHub's draft head
and base matched each retained receipt. The base was
`3205c5415ba4b32c4bed71038b593439aeba0b37`; candidate revisions were
`5b88d0dddca11b0de625fd8b81054e4e85539f78` (direct) and
`5a0e818b10bbd5ea4bd4ef7760a2e24c858433ec` (Tester).

The scoped caller Build `5b067ffc-355e-5f38-bca9-f80fa3ea6ab6` and runner Build
`fa5d6e88-9d74-5098-88ba-5c1d476d74b1` had successful Jobs on different Agents.
The original protected handoff digest was
`789fc5239cd9d66497551500812240b96e85ecc0654ec953df35f2b8a4838eda` for both its
baseline and candidate check. The native Console journey passed in 6.3 minutes.
Its scoped Profile v5 used the qualified Codex adapter digest
`0f72eeb3efd443b54c4730384ae0b994455d3a744640c4c1fba6d15a47a66d51`.
Those historical Runs used the source-pinned qualification adapter. The same
workspace and MCP behavior is now published in Octa 0.9.0; the stand pins that
release without a local plugin replacement. See the
[installation and release pin](../operations/local-stand.md).

The native qualification exposed transport and materialization failures.
Each was reproduced before its fix through an existing public boundary:

| Boundary | Observed Red | Observed Green |
| --- | --- | --- |
| Stand integration restart | Replacing the Server image rejected the retained integration because the image shipped another provider binary. | Restart retains the manifest-pinned executable and credentials; changing the installed executable still prevents startup. |
| Delivery provider upgrade | Installing a repaired provider conflicted with the original immutable adapter installation. | The installer retains the original provider and policy identities, installs the new exact provider separately and reuses an unchanged installation on replay. |
| Git publication scratch | The hardened Server had no writable system temporary directory, so the provider rejected candidate publication. | Git publication confines temporary state to its installed private input directory and removes it after rejection. |
| Trusted action deadline | A lost publication response followed by deadline expiry repeatedly returned invalid input and left the Run running. | The successor settles only the original operation through its cancellation boundary and records its measured usage and stopped state without requiring a user cancellation or reporting successful publication. |
| Reconciliation batches | Old failing Runs repeatedly opened the shared worker circuit, so newer Runs outside the first batch could remain admitted. | Individual failures are counted and logged with the exact Run ID, retain their original claim expiry and permit the next batch immediately; shared claim-store failures still fail the worker pass. |
| Built-in fan-out | A native fork looked up an external executor and repeatedly returned invalid input before either verification branch started. | The ordinary Flow owner retains the frozen typed payload and its declared fork outcome without an external executor. A separate cancellation regression verifies that an unfinished fork requires no external stop receipt. |
| Reader time allocation | Preparation consumed part of the Job window, so reserving the entire installed reader time ceiling rejected the scoped Tester before model startup. | The existing controlled execution regression fails at the physical backend boundary with a 29-second remaining Job and a 30-second installed ceiling, then passes when the helper is narrowed to the remaining allocation. Resource partition and isolation checks remain enforced. |
| Microsandbox CPU allocation | A 100-mCPU reader reservation left a 900-mCPU main workload, which Microsandbox cannot run. | Stand installation regressions require a whole vCPU for the reader, two in the scoped ordinary Build and matching local authority. Upgrades retain earlier Build and compiler identities and repair incomplete installations. |
| Unattended scoped MCP approval | Native Codex rejected `verify_candidate` before the host hook because its MCP default required interactive approval under policy `never`. | The public Octa invocation regression requires delegation only for explicitly listed MCP tools when the required blocking host authorizer is installed. Without that authorizer, or without an explicit list, no approval override is emitted. All 146 adapter tests pass, with one optional test ignored. |
| Published Octa installation | The previous pins selected 0.8.0; source staging tried to apply the qualification patch, and release staging rejected the published workspace capability. | The 0.9.0 pin, unmodified source staging, unchanged native bundle installation and common release staging pass. A package without the workspace capability is rejected before publication. Actual released Linux ARM64 bytes and the pinned source archive pass the OctaCity verifiers. |
| Exact access reference review | Console rejected an already covered plugin request when profile and resource responses serialized its fields in different orders. | Draft validation accepts the same identity, version and digest regardless of object key order; a different digest still requires an enclosing grant. The existing grant representation is retained. |
| Git capture | A depth-one checkout with omitted parents could not produce the candidate bundle. | The private capture Git retains the bounded shallow boundary and produces a verified bundle without running checkout hooks. |
| Completed runner accounting | Capture rejection discarded the completed model usage. | The failed Job retains completed runner records and usage without promoting a candidate. |
| Read-only candidate verification | A required-deliverable policy was mistaken for a request to capture another candidate, so Job signing failed. | The verifier retains that policy and all original private inputs while signing a read-only Job with materialization and no new capture. |
| Selected role preparation | Candidate bundle bytes were read as model text. | The selected role uses the exact retained candidate reader, excludes capture bodies and retains its selected textual context. |
| Job event persistence | PostgreSQL JSONB rejected a command's NUL byte before terminal completion. | The JSON payload column preserves the exact event through upgrade, restart, overlap and replay; conflicting bytes remain rejected. |
| Retained native trace | An otherwise successful reviewer was rejected because its JSON-encoded tool output contained NUL. | Original tool output bytes are accepted without rewriting; JSON framing, metadata, sensitive-material, size, sequence and capture-digest checks remain enforced. |
| Agent HTTP event delivery | A reverse proxy's HTML 502 response ended the Agent. | Transient non-protocol responses retry the original fenced batch and idempotency key; permanent authentication failures do not retry. |

Run the focused regression commands from the repository root (the PostgreSQL
case requires the disposable database prerequisites):

```sh
cargo test --locked -p octacity-changeset --lib
cargo test --locked -p octacity-github --lib publication_uses_only_its_installed_private_directory_for_git_scratch
cargo test --locked -p octacity-job --lib capture_rejection_keeps_completed_runner_accounting_without_a_candidate
cargo test --locked -p octacity-server-application --all-features --lib selected_role_prepares_candidate_context_without_reading_capture_files_as_text
cargo test --locked -p octacity-server-application --all-features --lib validation_materializer_publishes_the_invocation_contract_and_signs_every_original_input_once
cargo test --locked -p octacity-server-application --lib an_expired_trusted_action_settles_its_original_operation_and_leaves_running_without_a_user_cancel
cargo test --locked -p octacity-server-application --lib native_capture_preserves_json_encoded_control_bytes_in_tool_results
cargo test --locked -p octacity-server-application --lib factory_reconciliation_tests
cargo test --locked -p octacity-server-application --lib factory::execution::tests::factory_flow_tests
cargo test --locked -p octacity-server-store-postgres --all-features --test store_contract nul_bearing_job_output_survives_upgrade_replay_and_terminal_completion -- --ignored --exact
cargo test --locked -p octacity-coordinator --test coordinator
cargo test --locked -p octacity-lifecycle -p octacity-execution
python3 -m unittest tools.tests.test_local_stand_entrypoint
python3 -m unittest tools.tests.test_factory_delivery_setup
python3 -m unittest tools.tests.test_factory_stand_triage.FactoryStandTriageTests.test_guest_image_contains_only_reviewed_inputs_and_returns_the_verified_msb_identity
```

The guest image also qualifies local Git from the pinned Rust image before
publishing its immutable identity. The native probe first returned command
not found; the repaired guest ran Git and compared two fixture files. This
adds local candidate inspection without changing the step's read-only source
mount or granting forge credentials.

## Compatibility matrix

Task 5.5 uses the same disposable PostgreSQL/S3 prerequisites. It checks the
existing public storage/application/protocol boundaries; it does not reset a
stand, rewrite accepted definitions or require a real model/provider account.
Run every command to completion: Cargo stops at the first failing test target,
so an earlier partial run does not establish a passing matrix.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
cargo test --locked -p octacity-server-store-postgres --all-features \
  --test factory_flow_management --test factory_discovery \
  --test store_contract --test configurations --test internal_triggers \
  --test migrations -- --ignored --test-threads=2
cargo test --locked -p octacity-protocol -p octacity-server-factory \
  -p octacity-server-store -p octacity-server-job --all-features --lib
cargo test --locked -p octacity-server-job --all-features --test job_spec
cargo test --locked -p octacity-server-application --all-features \
  --test manual_trigger --test agent_registration
cargo test --locked -p octacity-server-application --all-features --lib \
  'factory_admission_tests::'
cargo test --locked -p octacity-server-application --all-features --lib \
  'factory_configuration_cqrs_tests::'
cargo test --locked -p octacity-server --all-features \
  --test factory_work_source_pilot -- --include-ignored --test-threads=1
pnpm --dir ui exec vitest run \
  src/features/factory/FactoryDefinitions.test.tsx \
  src/features/factory/FactoryPublication.test.tsx \
  src/features/factory/FactoryWorkForm.test.tsx \
  src/features/factory/FlowBindings.test.tsx \
  src/features/factory/FlowDocuments.test.tsx \
  src/features/factory/FlowCodeResources.test.tsx
```

| Boundary | Compatibility evidence |
| --- | --- |
| Saved Flow/Configuration versions | Exact publication replay and replacement preserve old versions; historical definitions remain readable when current execution is disabled or choices change. |
| Historical Work/Run upgrade | Frozen pre-backfill rows migrate without changing original Work, Run or current state. New Work cannot enter legacy backfill without explicit verified native import. |
| Repository-backed and source-free Builds | Mixed history survives additive migrations, independent pools, retry and cancellation; old Job templates and Trigger replay identities remain exact. |
| Source preparation | Managed input publication, retained preparation, provider-neutral selectors, revocation and lost acknowledgements preserve the admitted target and original Run. |
| Context and step resources | Legacy Context bytes omit new optional fields; exact task, selected source pins and accepted result provenance survive restore without granting sibling access. |
| Protocol/signing | Checked-in v1–v3 bytes and signatures remain stable; explicit v4 source-free intent negotiates separately, and incompatible revisions are rejected. |
| Ordinary CI/CD | Manual, schedule, webhook and internal Trigger paths retain ordinary Build causality, retry, suppression and terminal-outbox semantics independently of Factory. |
| Operator inspection | Component tests retain exact saved versions and inputs. The durable Source/Reporter pilot also checks real HTTP and Console inspection after Server restart with two provider vocabularies. |

Migration 0112 adds a typed 16 MiB bound to retained `flow_code_pins`, using the
existing Flow-publication storage ceiling. It preserves historical SQL NULL and
all valid bounded exact references. The migration neither edits 0109/checksums
nor rewrites Run documents, resource identities or replay digests. Its storage
regression starts from schema 0111, retains an original Run across upgrade and
repeated migration, rejects oversized/non-array updates and verifies the exact
snapshot again through a reconstructed store.

The durable pilot explicitly imports the native Issue before waiting for its
queued Work associations. A running normal Server performs bounded recovery;
test setup never seeds associations or broadens the one-time legacy migration.
This ordering also means import uses the already selected Issue workflow: the
only later business-status changes are the two explicitly reviewed transitions.

Local qualification covers macOS ARM64 with actual disposable PostgreSQL/S3 and
finite Source/Reporter peers. Physical isolated execution remains qualified by
the separate 5.1–5.4 journeys above; this matrix does not imply another host or
backend qualification or live-provider authentication. Common-authoring cutover,
the optional stand example and retained-client compatibility are documented in
[authoring migration](../reference/factory-pipeline-authoring-migration.md).

### Mandatory verification dispatch regression (2026-11-08)

The dispatch, ordering, one-slot admission, Console selection and installed
Tester instructions were changed through separate Red/Green cycles. Before
implementation, the tests observed missing mandatory dispatch, premature Tester
eligibility, the two-slot restriction and the old tool-triggered instructions.
The focused regression commands are:

```sh
cargo test --locked -p octacity-server-factory --lib
cargo test --locked -p octacity-server-application --all-features --lib factory::validation::tests::factory_protected_test_tests
cargo test --locked -p octacity-server-application --all-features --lib scoped
python3 -m unittest discover -s tools/tests -p test_factory_delivery_setup.py
cd ui
pnpm exec vitest run src/features/factory/VerificationLaunch.test.tsx src/features/factory/FactoryAuthoring.test.tsx src/features/factory/FlowGraphEditor.test.tsx
pnpm build
```

Green results: 348 Factory tests, eight protected-test adapter tests, 16 scoped
execution tests, 20 stand tests (one platform-specific skip), and 39 Console
tests. Clippy with `--all-features --lib --tests -- -D warnings`, Rust formatting,
Console lint/formatting, architecture checks and strict change validation pass.
The documentation changes have no executable behavior; strict OpenSpec
validation and whitespace checks cover them.

For a small implementation qualification, assign only the requested source
change to Coder. Candidate bundles, manifests and their identities belong to
trusted Agent capture. The model must not manufacture these publications; an
absent accepted specification remains absent.

The native run also exposed an expired-dispatch regression: when no Build had
been accepted, reconstructing private inputs after the node deadline prevented
settlement. The adapter regression first failed with `InvalidInput` for both
source-only and captured-deliverable cases, then passed after expired missing
operations delegated directly to the common fenced settlement path. Existing
Builds still require independently verified evidence; this is not a successful
validation result or a renewed execution window.

Native qualification used disposable PostgreSQL/S3, the standard Delivery image,
Octa 0.9.0 and Microsandbox 0.7.6 on macOS ARM64. Factory used the standard stand's
30-second ownership window. Both Flows admitted one active node and completed
all 14 nodes without stops:

| Scenario | Factory Run | Retained runner verdict | Resolved terminal |
| --- | --- | --- | --- |
| Accepted candidate | `8cc8e463-48ed-4c59-a3d2-8c02f4dfc168` | `acceptance: passed` | `verified_candidate` |
| Frozen operator check fails | `6c5b0fd8-3cf9-489b-a8c2-41b3eb544c5e` | `acceptance: failed` | `protected_validation_gate_failed` |

Each Run retained exactly one mandatory candidate-check Build. Its verified
completion preceded the first Tester attempt. The baseline check input, candidate
check input and final report named the same exact protected inventory within each
Run. Tester reported the actual verdict; its successful analysis completion did
not turn the second runner's failure into a pass. Both resolved terminals were
also confirmed in the persisted lifecycle checkpoint. No PR or GitHub update was
published, and the user's running stand, volumes and pipelines were unchanged.

The failure-path Run used the additively installed current Tester compiler and
Profile through the ordinary Runtime, Profile and Flow publication APIs. The
successful Run also confirms compatibility with an older pinned Tester Profile:
its redundant `start` call reused the single already accepted Build.

An earlier diagnostic deliberately gave the old compiler contradictory
instructions to omit tools and claim success. It timed out without final resource
accounting and entered an explicit wait for settlement; it produced no accepted
analysis or successful verification. This is fail-closed evidence, not a claim
that an optimistic AI response completed that diagnostic, nor qualification of
resource-accounting recovery. The completed failure-path Run above uses the
current installed instructions and the actual retained runner failure.

### One Tester profile, independent step execution

The stand publishes one current **Tester · Delivery** profile with the same
model, harness and AI settings for test preparation and optional CI analysis.
Each step selects its installed execution mode and reviews its own access.
Legacy profiles omit `execution_binding` in canonical serialization; their
content identities and existing Flow pins remain unchanged. Earlier stand data
is retained rather than rewritten.

Observed Red/Green boundaries for this correction:

- The core role-profile regression first rejected a reusable profile. It now
  accepts one exact profile in two steps with different qualified Builds and
  independent permissions.
- Application binding resolution initially rejected the second mode. Invocation
  and recovery tests then exposed inherited tools, credential-purpose coupling
  and the default Build pin. The same public boundaries now resolve and recover
  the actual selected Build while retaining the exact shared profile.
- The stand publication test initially observed three Tester publications rather
  than one; installation lacked the two shared modes. Repeated publication now
  keeps one current default, with independent source and private-reader compilers.
- Console tests initially displayed the common profile ceiling as required access,
  offered the author Build for CI analysis, and omitted the selected mode summary.
  They now require explicit per-mode access review, select the exact analysis
  Build and display the actual step request without implicit draft changes.

Commands used (Rust runs use a dedicated temporary target, debug info disabled,
incremental compilation disabled and two build jobs):

```sh
cargo test --locked -p octacity-server-factory
cargo test --locked -p octacity-server-application --lib
cargo test --locked -p octacity-server-application --lib factory::profiles
cargo test --locked -p octacity-server-api-rest --test v1_handlers factory_roles
python3 -m unittest discover -s tools/tests -p test_factory_delivery_setup.py
cd ui
pnpm exec vitest run src/features/factory
pnpm build
```

The full application run passed 1,065 tests; after the final diagnostics
correction, the 116-test profile suite and 17 REST role tests passed. The Factory
Console suite passed 453 tests, and the stand script suite passed 200 tests with
34 platform/environment skips. These are automated contract and fixture tests;
this correction did not rebuild or modify the operator's running stand or repeat
the native AI/PR journeys recorded above. The existing mandatory-CI and protected
inventory regressions remain in the passing application suite. Production bundle
budgets, all-target/all-feature Clippy, architecture and strict OpenSpec checks
are also required before completion. Documentation has no executable behavior;
its validation uses OpenSpec and whitespace checks.

The mode-switch regression first accepted a preparation/analysis request with
the other mode's credentials and tools still attached. The core publication
boundary now rejects it and accepts the selected mode's own request. Console's
draft-validation regression first omitted that blocker; it now reports
`execution_mode_permissions` at the step permissions without changing the draft.
The focused Red/Green commands were:

```sh
cargo test --locked -p octacity-server-factory --test role_profiles switching_a_reusable_profile_mode_rejects_access_left_from_the_other_mode
cd ui
pnpm exec vitest run src/features/factory/validateDraft.test.ts -t 'rejects leftover access'
```

After Green, the complete Factory core suite passed 407 tests, the application
profile suite passed 116 tests, the application validation suite passed 37 tests,
and the Factory Console suite passed 455 tests. Coverage includes mandatory CI
before analysis, independent protected evidence and rejection of AI attempts to
override failed checks. Core all-target/all-feature Clippy, Console lint and
production bundle budgets, architecture, formatting and strict change validation
passed. No native stand rerun was performed for this publication-boundary fix.

## Admission defaults and Factory definition deletion (2026-11-17)

The public boundaries are the ordinary snapshot editor, Factory definition
confirmation, the versioned management DELETE routes and the PostgreSQL store
operations. This follow-up uses the existing ConfirmedCommand, management policy,
version preconditions, security-scoped replay and audit/outbox transaction; no
new browser persistence or external publication is introduced.

Observed Red → Green:

- `pnpm exec vitest run src/features/factory/IssueAdmission.test.tsx`: enabling
  admission originally returned empty priority/risk maps; defaults now use Project
  order and unambiguous exact platform risk IDs. A filter scenario originally
  rendered a checkbox for every choice; it now adds/removes allowed values through
  compact selectors. Re-selecting the same source originally cleared reviewed
  mappings; the regression now retains them. EN/RU advanced controls have visible
  risk labels, and unknown risk choices are conservative until reviewed.
- `pnpm exec vitest run src/features/factory/FactoryDefinitions.test.tsx -t
  'confirms pipeline deletion'`: the delete action was missing; confirmation now
  sends the reviewed version/key, refreshes discovery and clears the removed
  selection. Cancellation/transport behavior reuses ConfirmedCommand.
- `cargo test --locked -p octacity-server-api-rest --test v1_handlers
  factory_definition_deletion_requires`: the DELETE route originally returned
  404; it now validates headers before dispatch. Both Flow and Configuration
  deletion have closed no-store receipts and authorization-before-mutation tests.
- `cargo test --locked -p octacity-server-store-postgres --test
  factory_flow_management -- --ignored --nocapture`: the new store API was absent;
  deletion now preserves exact history and restart replay. A later publication
  initially resurrected a removed Flow, and a referenced Flow could initially be
  deleted; both negative regressions now pass.
- `cargo test --locked -p octacity-server-store-postgres --test factory_discovery
  deleted_configuration -- --ignored --nocapture`: a deleted Configuration was
  initially still current/selectable. It is now hidden and fresh admission is
  rejected while the original Run remains readable.
- `node --test --test-name-pattern 'admits compact admission'
  ui/scripts/verify-architecture.test.mjs`: the reviewed aggregate allowance was
  absent. A bounded 4 KiB addition to each aggregate now admits the measured
  feature while the independent near-ceiling case still rejects another KiB.

PostgreSQL commands use `OCTACITY_POSTGRES_URL` pointing to a separate disposable
service, with random per-test databases. The running local stand database is not
used. Rust checks use `CARGO_BUILD_JOBS=4 CARGO_INCREMENTAL=0
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`.

Final integration results:

- `pnpm test:unit`: **47 script tests + 1,281 component/unit tests passed**.
- `pnpm exec playwright test tests/browser/factory.spec.ts
  tests/browser/factory-canvas.spec.ts`: **30 passed**, including EN/RU keyboard
  operation, visible risk labels, compact filters, deletion confirmation and
  narrow-screen overflow checks.
- `cargo test --locked -p octacity-server-api-rest --test v1_handlers`:
  **300 passed**, including the extended authorization inventory.
- `cargo test --locked -p octacity-server-store-postgres --test
  factory_flow_management -- --ignored --nocapture`: **4 passed**.
- `cargo test --locked -p octacity-server-store-postgres --test factory_discovery
  -- --ignored --nocapture`: **49 passed** after repairing three historical
  migration fixtures. Those fixtures now seed pre-upgrade configurations through
  the existing frozen legacy writer; current-schema setup still uses the ordinary
  store. No old-schema compatibility path was added to production code.
- All-feature library Clippy with `-D warnings` passed for store-postgres,
  application, REST and the server composition; targeted Clippy also passed for
  the two changed PostgreSQL test binaries.
- `pnpm build` (TypeScript, Vite and bundle/source architecture), `pnpm lint`,
  `pnpm format`, Rust formatting, repository architecture and strict OpenSpec
  validation passed. Generated REST client contracts were refreshed.

The measured bundle uses 1,632,355 JavaScript bytes / 1,720,972 total static bytes.
The explicit aggregate allowance increased by 4 KiB each; entry/CSS/asset-count
limits remain unchanged, and the independent synthetic test still rejects another
KiB near either aggregate ceiling. No dependency was added.

The packaged native Delivery/PR qualification is not rerun for these authoring and
lifecycle changes; no live pipeline is deleted and no stand rebuild is performed.

## Deletion review regressions (2026-11-17)

Four reviewed paths are covered through their existing public boundaries:

1. `pnpm exec vitest run src/features/factory/FactoryDefinitions.test.tsx -t
   'without discarding'`: Red lost the new pipeline-name control after deleting
   the previously expanded Flow. Green preserves the independent draft and still
   clears the deleted selection. The EN/RU narrow-screen browser deletion case
   also keeps an unrelated named draft open through confirmation.
2. The same component suite with `-t 'blocks draft creation'`: Red disabled
   deletion when capability discovery failed. Green keeps both Flow and
   Configuration deletion available while authoring remains disabled; normal
   server-side authorization is unchanged.
3. `cargo test --locked -p octacity-server-store-postgres --test factory_discovery
   deleted_flow_blocks_fresh_admission -- --ignored --nocapture`: Red admitted new
   Work through Configuration v1 after v2 moved to another Flow and the original
   Flow was deleted. Green rejects fresh use of the removed closure, preserves
   original admission replay/exact reads, and still admits the new Flow via v2.
4. `cargo test --locked -p octacity-server-store-postgres --test
   factory_flow_management deleted_subflow -- --ignored --nocapture`: Red
   published a new parent retaining a removed subflow. Green checks the entire
   closure under stable-order transaction locks while retaining exact history and
   original publication replay. Publication locks are acquired before updating
   the root, avoiding shared-to-exclusive lock upgrades across dependencies.
5. `cargo test --locked -p octacity-server-application --lib
   flow_preview_rejects_removed_subflows`: Red accepted the removed child in
   preview; Green returns an unavailable-reference diagnostic at `/root/nodes`.
   Available children remain valid and retained exact reads stay available.

Integration results for this correction:

- `pnpm exec vitest run src/features/factory/FactoryDefinitions.test.tsx`:
  **14 passed**.
- `pnpm exec playwright test tests/browser/factory.spec.ts`: **8 passed**,
  including the EN/RU narrow-screen independent-draft deletion regressions.
- `cargo test --locked -p octacity-server-application --all-features --lib
  factory::authoring`: **112 passed**.
- `cargo test --locked -p octacity-server-store-postgres --test factory_discovery
  --test factory_flow_management -- --ignored --nocapture`: **50 + 5 passed**.
- `cargo test --locked -p octacity-server-api-rest --test v1_handlers`:
  **300 passed**.
- All-feature library Clippy with `-D warnings` passed for store-postgres,
  application, REST and the server composition. `pnpm build`, `pnpm lint`,
  `pnpm format`, Rust formatting, repository architecture, strict OpenSpec
  validation and `git diff --check` passed. Bundle ceilings are unchanged.

The same separate disposable PostgreSQL configuration and bounded Rust build
settings from the preceding section apply. No live stand changes or PR publication
are needed for these regressions.

## CI triage Context fixture recheck (2026-11-17)

The reported `Flow context binding` panic at line 833 matches the previous
fixture that supplied an arbitrary Project specification as Context. The supplied
triage template instead explicitly selects `work_task: task`. The corrected
fixture supplies the admitted Work task with source kind
`Task` and logical identity `task`; production Context checks remain unchanged.

Rechecked the exact CI test on the current working tree:

```sh
cargo test --locked -p octacity-server-application --all-features --lib   factory::profiles::tests::factory_role_materialization_tests::mcp_evidence::triage_eligibility::triage_eligibility_committed_results_prepare_the_gate_and_only_the_declared_successor   -- --exact --nocapture
cargo test --locked -p octacity-server-application --all-features --lib   factory::profiles::tests::factory_role_materialization_tests::mcp_evidence
```

The exact case passed, then all **22 related MCP/triage tests passed**. The
workspace-wide application suite was not repeated. No new executable correction
was necessary in this recheck: the CI/earlier Red and fixture Green are already
documented above. This documentation-only evidence update has no TDD behavior.
CI must run a revision containing the fixture correction to exercise it.

## Admission reselection and deletion focus regressions (2026-11-17)

Run from `ui/`:

```sh
pnpm exec vitest run src/features/factory/IssueAdmission.test.tsx -t 'restores Project priority defaults'
pnpm exec vitest run src/features/factory/FactoryDefinitions.test.tsx -t 'restores focus'
pnpm exec playwright test tests/browser/factory.spec.ts --grep 'deletes a pipeline'
```

The priority regression first failed (Red) because clearing and reselecting
Priority produced an empty conversion. Green restores the Project-ordered
`urgent: 100, routine: 0` fixture weights, retaining the independent risk mapping
and filter. Existing reopen/unchanged-selection tests retain reviewed weights.
The initial and reselected defaults use the same calculation.

The deletion regression first failed (Red) because focus fell to `body` after
discovery removed the trigger. Green restores focus to the corresponding retained
list heading through the existing confirmation fallback. Component tests cover
both Flow and Configuration with and without an unrelated named pipeline draft;
the browser regression verifies EN/RU at narrow width. Headings remain available
when creation is disabled, so focus restoration needs no execution inventory or
discarding another draft. Cancellation keeps the original connected trigger.

After these corrections, the two component suites passed **6 + 16 tests** and
the full `factory.spec.ts` browser suite passed **8 tests**. No server changes or
live-stand mutation are needed to qualify these UI behaviors.

The related field authoring/publication and shared confirmation/intent suites
passed **55 tests**. Production build (including TypeScript and existing bundle
ceilings), lint, repository architecture and strict OpenSpec validation passed.
The production output measures **1,632,591 JavaScript bytes / 1,721,208 total static
bytes**; no bundle limit or dependency was changed for these corrections.

## Validation-to-step navigation regression (2026-11-17)

From `ui/`, run:

```sh
pnpm exec vitest run src/features/factory/FactoryPublication.test.tsx -t 'selects and focuses an unconfigured step'
pnpm exec playwright test tests/browser/factory-canvas.spec.ts --grep 'validation blockers select'
```

Red reproduced an unchanged selected step while a connection was being built:
the validation button clicked the graph card and accidentally set a connection
target. Even ordinary navigation focused only the enclosing step rather than
its missing executor controls. Green uses native focus to select a graph step,
then the existing field-path anchors to focus the AI-executor/installed-command
section. No timer, global event, new navigation state or server mutation is needed.

The component regression covers ordinary and connecting modes without a draft
mutation. Browser EN/RU cases navigate to both an unconfigured AI step and a Build
command and assert selection, the displayed step name, focus and the unchanged
pending connection target. These tests do not publish a pipeline or affect the
running stand.

Verification: the seven affected component suites (`FactoryPublication`,
`FlowCanvas`, `FlowGraphEditor`, `BudgetSettings`, `StepExecutor`, `CommandStep`,
`FlowPrimitives`) passed **119 tests**. The full `factory-canvas.spec.ts` and
`factory.spec.ts` browser suites passed **32 tests**. TypeScript, production build
with the unchanged bundle ceilings and lint passed. Production output is
**1,632,826 JavaScript bytes / 1,721,443 total static bytes**.

## Permission suggestions and actionable errors (2026-11-17)

The ordinary stand's reported `/limits/permissions` failure contained the
`candidate.publisher` example plugin with an all-`a` digest. Earlier access review
had promoted an unselected publication placeholder into step/Flow/admission
requests. This is distinct from the misleading retained-value badges: missing
entries in a paginated catalog or an initial ceiling are not proof of revocation.

From `ui/`, the Red/Green regressions are:

```sh
pnpm exec vitest run src/features/factory/FactoryPublication.test.tsx -t 'explains unavailable permissions'
pnpm exec vitest run src/features/factory/ResourceEditors.test.tsx -t 'keeps saved permissions outside suggestions'
pnpm exec vitest run src/features/factory/AccessRequirements.test.tsx -t 'does not propose access from'
pnpm exec vitest run src/features/factory/validateDraft.test.ts -t 'requires an installed publication target'
```

Red showed incorrect execution-limit labels, destructive unavailable hints on six
saved permission groups, and a plugin grant proposed without an installed target.
Green labels admission/execution permissions accurately, focuses their actual
controls in EN/RU, explains server rejection, retains selections neutrally and
requires an installed publication target before suggesting its grants. Review
never silently removes existing grants or infers authority from catalog names.

The seven affected component suites passed **92 tests**, including the existing
shared-profile and publication-target regressions. The graph/Factory browser
suites passed **32 tests**. Production build and TypeScript passed with unchanged
bundle ceilings: **1,633,889 JavaScript bytes / 1,722,506 total static bytes**.

## Installed deliverable defaults for ordinary examples (2026-11-17)

The public `OpenFactoryPresetDraftQuery` regression installs capture scopes
`automation` and `frontend`, then opens Ticket delivery without selecting any
executors or publishing resources. Both implementation and protected validation
must receive those permitted paths, preserve `tests/protected` as forbidden and
require one `repository_changes` file in either directory. The query must not
write mutation evidence. No Project-specific directory or logical stage dispatch
is added to the implementation.

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test -p octacity-server-application --lib \
  ordinary_delivery_draft_uses_installed_capture_paths_for_producer_and_validator_deliverables
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test -p octacity-server-application --all-features --lib factory::authoring::factory_presets
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo clippy -p octacity-server-application --all-features --lib -- -D warnings
```

Red returned the unrelated `docs`, `scripts`, `src`, `tests/unit` policy and three
mandatory file categories. Green returned the installed scopes and one required
file; all **31 preset regressions passed**, including the `--all-features` run.
Clippy with warnings denied, Rust formatting and the architecture check passed.
Existing tests also cover opening
examples without installed capture metadata and resolving the stricter headless
qualification policy. Published versions remain immutable.

## Offline Delivery UI verification and terminal outcome (2026-11-17)

The environment regression first failed because no installed preparer existed.
After adding it, a Node check resolves installed dependencies and generated API
files from a disposable checkout, reaches a deliberately failing assertion and
leaves the original untouched. Package/lockfile drift is rejected before staging.
A separate Red exposed incorrectly rejecting an extra source-only generator test;
the manifest now compares the explicit inputs frozen in the filtered build context.
The runner regression was Red with `environment_unavailable` and Green with a
completed assertion failure (`matched`). Installed author instructions and both
ordinary verifier declarations have their own Red/Green contract checks.

The filtered-context regression first rejected the new preparer; the allowlist now
includes exactly that reviewed file and still excludes arbitrary neighboring
scripts. Image-builder tests cover the pinned target, image inspection and reuse;
legacy gateway checks inspect only the gateway stage, not later Dockerfile stages.
Stand image, Runtime and Compose tests create temporary Git repositories with a
local fixture identity and commit signing disabled for all fixture revisions.
The Delivery UI image tests also support direct execution with
`python3 tools/tests/test_factory_delivery_ui.py` from the repository root.

```sh
python3 -m unittest discover -s tools/tests -p test_delivery_ui_environment.py
python3 -m unittest discover -s tools/tests -p test_factory_delivery_ui.py
python3 -m unittest discover -s tools/tests -p test_factory_delivery_setup.py
python3 -m unittest discover -s tools/tests -p test_verify_local_stand_context.py
```

The real Linux ARM64 qualification builds the `ui-verification` Docker target from
a credential-free source snapshot, then runs the actual isolated runner with
Chromium. The browser visits a live Vite server, resolves React and loads a
generated TypeScript API contract; its cache is confined to scratch. A source
without the requested hint yields `completed / matched`; adding
the hint yields `completed / not_matched`. An attempted write to prepared source
fails in both cases. Network and container root are read-only. The disposable
Docker harness alone uses `--privileged` to permit the nested PID/proc mount
namespaces; this grants no new authority to the installed Microsandbox check.
It does not execute a model-authored script on the host or publish a candidate.

For a manual image build, pass `octa-source` and `ui-octa-sources` as named
Docker build contexts. The first is the current verified Octa checkout. The
second contains the current and retained verified Octa checkouts in directories
named after their `octa-runner-protocol` versions. The stand's image preparer
stages both contexts from the pinned archives.

```sh
OCTACITY_TEST_DELIVERY_UI_IMAGE=octacity/ui-verification:review \
  python3 -m unittest discover -s tools/tests -p test_delivery_ui_environment.py
```

That opt-in command passed all three tests locally. It qualifies the installed
browser and namespace boundary, not a complete native Delivery/PR journey.

The server summary regression first lacked the completed failure terminal. Green
projects the exact resolved root terminal, outcome category and source attempt,
without private payloads. Existing successful-terminal acceptance tests remain
unchanged. UI regressions were Red because the overview lacked a cause and Run
lists displayed only `completed`; Green displays the configured `blocked`
outcome, environment explanation and exact diagnostic link. Arbitrary model prose
never enters this summary; command statuses use a closed allowlist.

```sh
cargo test --locked -p octacity-server-store --lib
cargo test --locked -p octacity-server-api-rest --lib
pnpm --dir ui exec vitest run src/shared/FactoryRunSummary.test.tsx src/features/factory/FactoryViews.test.tsx src/features/factory/FactoryExplorer.test.tsx
pnpm --dir ui exec playwright test tests/browser/factory.spec.ts tests/browser/factory-canvas.spec.ts
```

The complete tools suite passed 708 tests (45 environment-dependent skips).
The store/API libraries passed 140/13 tests, the focused UI suites passed 16,
and the Factory browser suites passed 32. Production build and all-features
library Clippy pass. The Console JS allowance increases by 1536 bytes for the
visible outcome and reason; the overall static asset ceiling stays unchanged.
Documentation edits have no executable behavior and are checked with repository
architecture/documentation checks and `git diff --check`.

A further author-instruction regression was Red because Vite's writable cache and
config-loader requirements were missing. Green explicitly directs the test author
to scratch caches and a runner/self-contained config, preserving the read-only
toolchain. The Linux qualification exercises that recipe with a real Vite server.

## Delivery environment review regressions (2026-11-17)

The fingerprint rejection evidence below records the original implementation.
Current [target-revision API preparation](../operations/local-stand.md) regenerates
the selected revision's contract offline when producer inputs differ.

Four behavioral corrections use the existing installer, runner, verified report
and Console seams:

- Changing only the architecture checker after freezing the tools was Red with
  `ui_schema_mismatch`. Green fingerprints only `generate-api.mjs` and its three
  local generator imports; dependency and generator drift still fail closed.
- A committed documentation change was Red because the installer chose another
  image tag. Green hashes committed blobs/modes admitted by the Docker context
  policy and pinned upstream inputs. A changed Node pin still builds a new image;
  a stable tag derived from the inspected content, rather than the source-cache
  tag, pins the derivative guest. A real BuildKit regression rejects a bare
  `sha256:` config ID in `FROM`; the content-derived local reference builds offline.
  Pure Docker-rule matching is cached with bounded caches; its 30 existing
  behavior tests passed before and after that performance-only refactoring.
- The standard installer test was Red because shell commands contained mandatory
  UI preparation. Green publishes separate ordinary and explicit UI pairs. The
  installed ordinary declaration reaches a failing assertion with no UI tree and
  with an unrelated UI lockfile. The Linux browser test qualifies isolation
  independently; portable runner assertions disable only that Linux wrapper.
- A mismatched lockfile was Red because its exact failure disappeared. Green
  retains a closed preparation code in the baseline report and safe Job stderr.
  The verified report contract accepts only the four finite reasons and rejects
  arbitrary text. Four Console cases were Red with the generic explanation;
  Green shows a specific recovery action for each reason. The domain vocabulary
  is shared by report validation and public summary/schema projection.

```sh
python3 -m unittest discover -s tools/tests -p test_factory_delivery_ui.py
python3 -m unittest discover -s tools/tests -p test_delivery_ui_environment.py
python3 -m unittest discover -s tools/tests -p test_factory_delivery_setup.py
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --lib factory_command_observation_tests
pnpm --dir ui exec vitest run src/shared/FactoryRunSummary.test.tsx
```

No published Flow, Run or Build is rewritten by these changes. Updating the stand
adds compatible current commands; operators select a matching ordinary/UI pair
and publish their new Flow/Configuration version. These regressions do not claim
a complete model-driven Delivery or draft-PR qualification.

Final verification after these corrections: tools **710 tests** (46 expected
environment-dependent skips); application command contracts **62** and preset
contracts **31**; store/REST libraries **140/13**; focused Console suites **20**;
Factory browser suites **32**. The opt-in Linux Vite/Chromium environment suite
passed **3/3**, and the image/real-BuildKit suite passed **4/4**. The finite-cause
regression also covers a prototype-property string from subprocess stderr and
confirms that it becomes `toolchain_unavailable` without copying the text.
The required API generator modules are each checked for drift independently.
All-features library Clippy with warnings denied, Console build/lint/format,
architecture and whitespace checks pass. Four translated recovery explanations
add 1204 measured production bytes; each aggregate allowance grows by 1536 bytes,
with no new runtime dependency or per-asset allowance change.

## Safe UI check execution diagnostics (2026-11-22)

The public CLI regression
`test_check_failure_retains_only_a_safe_reason_in_baseline_and_candidate_reports`
was Red because failures after environment preparation retained no cause. Green
retains only closed codes for a harness error, timeout, bounded output overflow,
reported missing module/browser and exit 1 without the assertion marker. Both
report modes exclude source, path, stdout/stderr and secret canaries. Existing
assertion regressions still reach a conclusive failed/passed result.

The report → published verification gate → Run completion test was Red because
its typed contract rejected the new vocabulary. Green accepts these reasons only
on indeterminate classes and preserves each one through the real Flow runner.
The observation verifier still rejects arbitrary process text and fabricated
matched findings. Six Console cases were Red without the corresponding messages;
Green renders a corrective explanation for every safe code.

`validation_rework_retains_the_exact_candidate_and_closed_context_after_restart`
now also checks the exact remediation, failed class data passed to diagnosis,
verification of both candidate revisions, and absence of protected inventory
Artifact grants in developer Context. This characterizes the existing bounded
rework path; production routing did not need changing. The stored input rows have
no chronological ordering, so candidate identity, not vector position, selects
the corresponding verification. The developer receives diagnostic remediation,
not private test source or raw logs.

Focused commands:

```sh
python3 -m unittest tools.tests.test_delivery_ui_environment
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test -p octacity-server-application --all-features --lib candidate_preparation_
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test -p octacity-server-application --all-features --lib factory_command_observation_tests
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test -p octacity-server-application --all-features --lib validation_rework_retains_the_exact_candidate_and_closed_context_after_restart
pnpm --dir ui exec vitest run src/shared/FactoryRunSummary.test.tsx
```

The new vocabulary changes report schema identities; published old contracts are
not silently rewritten. Use the dependency-update preview for explicit adoption.
No stand pipeline was launched for these regressions. The optional native Linux
browser test is separate and requires `OCTACITY_TEST_DELIVERY_UI_IMAGE`; a skip is
not an end-to-end browser qualification. Documentation-only edits have no
executable TDD boundary. The six translated explanations add 1227 JavaScript
bytes / 1268 total production bytes; both aggregate budgets increase by 1536
bytes, with independent overflow regressions and unchanged dependency/CSS/asset
count ceilings.

Final checks for this change: the repository tools suite passed **763 tests**
(**48** environment-dependent skips); focused all-features application tests
passed **13** cases (observation contracts, candidate cause validation/summary and
restartable rework); Console summary/dependency preview suites passed **40** and
bundle architecture **26**. API generation, TypeScript/Vite build, ESLint,
Prettier, all-features library Clippy with warnings denied, Cargo formatting,
workspace architecture and whitespace checks passed.

## Retained observation contracts and safe rework observations (2026-11-22)

Two review regressions were Red before their fixes:

- `accepted_observation_with_the_original_report_schema_recovers_after_vocabulary_upgrade`
  failed compilation/observation with the manually frozen historical four-reason
  output schema. Green observes the accepted ordinary Build through the retained
  output source. Missing `report_version` now selects v1 and serializes without a
  new field, preserving the historical native task contract. Explicit v2 selects
  ten frozen reasons. A separate Red/Green guard rejects v2 reasons under v1 and
  unknown future versions; schema generation no longer depends on global `ALL`.
- `test_candidate_passes_only_bounded_numeric_assertion_feedback_and_rejects_private_text`
  lost a failed numeric observation. Green retains acceptance line, comparison,
  expected and actual, and rejects strings, private source fields, satisfied
  comparisons and missing usable data. Only 1–65535 public acceptance line
  coordinates, signed safe integers and three finite comparisons are allowed.
  The runner bounds feedback to 32 observations per class; the independent Rust
  report verifier checks the same outcome and data constraints. Its regression
  was Red on the unknown `assertions` field before the typed contract was added.

The real restartable rework regression was Red at the published report boundary.
Green proves report class observations → diagnostic input with public acceptance
Context → developer `validation_feedback` alongside remediation → corrected
candidate verification. Its fixture deliberately keeps the classifier's generic
recommendation: the separate assertion data, not inferred prose, must survive.
Private inventory grants remain excluded. Code review rework uses an empty
feedback list; historical report JSON omits the new empty assertion list.
`implementation_defect_without_safe_test_feedback_escalates_without_a_blind_rework`
was Red because an uninformative legacy failure still caused a second developer
attempt. Green independently fences that recommendation in the graph: all class
outcomes must be determinate, a failed class must exist, and every failed class
needs safe observations. Otherwise escalation retains one implementation attempt.
The CLI regression also rejects an array masquerading as a comparison string;
it was Red before the explicit type guard, rather than emitting a report that
the Rust reader would later reject.

Installer regressions were Red until current native declarations selected v2,
required feedback for standard Tester checks, and supplied author/Coder protocol
instructions. Imported legacy packs keep their own policy. Shared class schemas
are explicitly bundled in the base/Delivery manifests and Docker context;
release-manifest and context regressions exposed the missing allowlist entries
before correction. UI text now distinguishes absent assertion proof from absent
usable failure data. Adopting new data bindings is an explicit Flow version change;
accepted historical Runs are never rewritten or automatically rerun.

Focused commands (Cargo commands use `CARGO_PROFILE_DEV_DEBUG=0
CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0`):

```sh
cargo test -p octacity-server-application --all-features --lib accepted_observation_with_the_original_report_schema_recovers_after_vocabulary_upgrade
cargo test -p octacity-server-application --all-features --lib historical_observation_contract_rejects_new_reasons_without_changing_its_wire
cargo test -p octacity-server-application --all-features --lib candidate_assertion_feedback_is_numeric_closed_bounded_and_only_describes_failed_assertions
cargo test -p octacity-server-application --all-features --lib validation_rework_retains_the_exact_candidate_and_closed_context_after_restart
cargo test -p octacity-server-application --all-features --lib implementation_defect_without_safe_test_feedback_escalates_without_a_blind_rework
cargo test -p octacity-server --test factory_observation_schemas
python3 -m unittest tools.tests.test_delivery_ui_environment
PYTHONPATH=tools python3 -m unittest tools.tests.test_factory_delivery_setup
python3 -m unittest discover -s tools/tests -p test_verify_local_stand_context.py
pnpm --dir ui exec vitest run src/shared/FactoryRunSummary.test.tsx
```

Verification: tools **764 tests**, **46** environment-dependent skips; final
runner/installer subset **41**; application command contracts **62**, protected
validation **10**, preset contracts **33**, plus restartable rework, missing-data
escalation, bounded classification routes and Run-summary causes. Offline packaged
schema tests **2** passed. A direct current Rust resolver check kept both historical
v1 and explicit v2 profiles with distinct pins and unchanged catalog input. Console
summary/dependency suites (**40**, including the updated **23** summary cases),
production build/budgets, lint/format, strict all-features library Clippy, Cargo
formatting, workspace architecture and whitespace checks passed. Follow-up messages
fit the existing bundle allowances.

No live stand pipeline was launched, resumed or cancelled. Optional Linux guest
checks remain separate; portable fixtures exercise the actual Node runner without
claiming native browser qualification. Documentation-only changes require no
executable TDD cycle.

## Fractional UI measurements without lossy rounding (2026-11-22)

The installed-instruction regression
`test_installed_tester_instructions_preserve_fractional_comparisons` was Red:
the selected Tester compiler still instructed authors to round measurements.
Green replaces that guidance with Boolean 1/0 from the original predicate, or
one positive scale whose safe integer results preserve the original comparison's
truth value. If scaling cannot be guaranteed, the Boolean representation is used.

`test_fractional_measurements_preserve_failed_and_passed_results_with_boolean_or_exact_scale`
executes the actual candidate runner with real JavaScript fractional comparisons.
A failed `20.4 <= 20.2` survives as `equal(expected=1, actual=0)` or as
`less_or_equal(expected=202, actual=204)` with scale 10. Both reports retain
`failed` plus the safe observation, rather than `indeterminate`; the reciprocal
passing comparison remains `passed` in both modes. The fixture also checks that
independent rounding would erase the failing predicate. Expected retained values
are specified literals. The runtime already supports these integer encodings;
its decoder and wire schema did not require modification or relaxed validation.

```sh
PYTHONPATH=tools python3 -m unittest tools.tests.test_factory_delivery_setup.FactoryDeliverySetupTests.test_installed_tester_instructions_preserve_fractional_comparisons tools.tests.test_delivery_ui_environment.DeliveryUIEnvironmentTests.test_fractional_measurements_preserve_failed_and_passed_results_with_boolean_or_exact_scale
PYTHONPATH=tools python3 -m unittest tools.tests.test_factory_delivery_setup tools.tests.test_delivery_ui_environment
python3 tools/check_architecture.py
git diff --check
```

The focused modules passed **43 tests**, with **2** optional environment skips;
workspace architecture and whitespace checks passed. Documentation-only edits
have no executable TDD boundary. No live stand pipeline was launched or resumed.

## Catalog schema transition and candidate preparation causes (2026-11-17)

The Delivery guest CA regression builds the actual derivative Dockerfile through
`prepare_guest_image` with `--network none`, then verifies that the public stand
CA is trusted by the resulting system bundle. Red reproduced
`update-ca-certificates: not found` on the slim Debian UI toolchain; Green uses
the explicit `ca-certificates` package in the verification target. The test
substitutes the native Microsandbox import and sandbox-download boundaries only;
it executes the real OCI build and OpenSSL trust check, without starting the stand.

```sh
OCTACITY_TEST_DELIVERY_UI_IMAGE=<built-ui-verification-image> \
  PYTHONPATH=tools:tools/tests python3 -m unittest \
  test_factory_delivery_ui.FactoryDeliveryUIBuildTests.test_delivery_guest_builds_offline_and_trusts_the_public_stand_ca
```

The default-resume regression was Red because the old observation compiler still
reached the new server preflight. Green stages a compatible active catalog first,
archives the complete original catalog, and retains the original Run/Configuration
receipts and disabled intake. A second resume keeps the installed bytes unchanged.
The strict server-loader regression reconstructs a pre-diagnostic report schema,
confirms that loading it is rejected, passes the mixed old/current catalog through
the same Python retirement owner, and loads the resulting catalog with the real
`FileProfileInstaller`. Report references now come from the packaged Rust
`factory-observation-schemas` command, rather than Python's imitation of typed
JSON serialization. The command reads one bounded JSON array on stdin and writes
one complete reference array on stdout; invalid input produces a generic error
on stderr with no partial schema response or private input content.
The cross-language regression sends a native contract containing `enum: [1e-7]`
through Python and the actual Rust CLI. Red removed a compatible command because
Python emitted a different numeric spelling; Green preserves its exact reference
while retiring a stale report in both commands and protected validation. The
existing loader regression retains supported decimal-string integer bounds.
The Python process-adapter test covers a single offline batch for commands,
protected validation and promotions. Installer tests substitute only the
packaged-process boundary; the cross-language test executes the real CLI.

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server --test factory_observation_schemas
PYTHONPATH=tools:tools/tests python3 -m unittest \
  test_factory_delivery_setup.RuntimeCatalogUpgradeTests.test_catalog_resolves_all_observation_references_in_one_offline_packaged_request
```

Compatible command references remain byte-for-byte unchanged, and preflight is
not bypassed. The lifecycle still owns atomic replacement and rollback.

The candidate-runner regression was Red with an anonymous indeterminate class.
Green retains the finite cause on that exact class. The released verification
gate/Run-summary regression was Red because its input contract rejected the class
cause. Green verifies an actual completed gate outcome and the exact same cause
in the public completion summary. Report validation separately accepts all four
closed reasons only on indeterminate classes, rejects arbitrary text and rejects
attaching a preparation failure to a passed or failed assertion. The Console
regression covers a candidate gate without a command-observation status.

```sh
PYTHONPATH=tools:tools/tests python3 -m unittest test_factory_stand_recovery.FactoryStandRecoveryTests.test_resume_retires_old_observation_schemas_before_server_preflight_and_archives_the_original
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server --lib command_file_freezes_optional_observation_criteria_with_the_native_task
PYTHONPATH=tools:tools/tests python3 -m unittest test_delivery_ui_environment.DeliveryUIEnvironmentTests.test_candidate_retains_the_safe_preparation_cause_on_its_indeterminate_class
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --lib candidate_preparation
pnpm --dir ui exec vitest run src/shared/FactoryRunSummary.test.tsx
```

These checks use disposable catalogs, verified fixture inputs and the normal
loader/runner contracts. They do not rewrite the operator's live installation or
claim an end-to-end model execution or draft-PR qualification. Documentation-only
changes have no executable behavior and use the architecture/whitespace checks.

Final checks for this slice: **712 tools tests** (46 environment-dependent skips),
including the final **20 recovery** and **22 Delivery installer** checks; **39
validation**, **62 command**, **50 reporting** and **31 preset** application
contracts; **356 Factory**, **140 store**, **13 REST** and **15 server file-loader**
checks. Console regressions passed **21** tests and Factory browser suites **32**;
the opt-in Linux environment suite passed **4**. Production build, ESLint,
Prettier, Rust formatting, architecture/whitespace and all-features library Clippy
with warnings denied passed. No new Console budget allowance was needed.

### Logical execution contracts (change task 12.1)

The installed-catalog tests distinguish a logical interface from its physical
Build/task binding. The first Red failed because this boundary had no logical
contract API. The next Red showed that registration accepted changed native
outputs and wider command permissions, and accepted a profile compiler with the
wrong result category. Green rejects those declarations, including excess CPU resources, while retaining both
physical implementations of an unchanged interface. Explicit major, input-schema,
evidence-capability and authority changes do not match the published logical
requirement, even when the display identity stays the same. Ordinary exact Builds
without an installed logical declaration do not participate in this lookup.

The observation-schema regression additionally changes the native report schema
while preserving the declared outputs. Red accepted the inconsistent compiler
metadata; Green rejects it through the existing primary-output check. These are installed capability tests, not a claim that a CA
package was installed or that a live Run selected a newer guest.

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-factory --lib execution_contract_tests
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-factory --lib
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --lib factory_configuration_cqrs_tests::profile_selection
```

The existing publication suite also checks exact candidate Profile/Build
validation and selected input/Context contracts. Task 12.1 supplies the logical
metadata and catalog boundary only. Run admission freezing and installer-owned
current implementation selection remain tasks 12.2–12.3; no operator pipeline
update or stand rebuild is needed to verify this domain slice.

Observed results for this slice: **360 Factory library tests** and **25 application
publication tests** passed. All-features Factory/application library Clippy with
warnings denied, Rust formatting, architecture checks and strict OpenSpec
validation passed. Live stand/model/PR qualification belongs to task 12.5.


### Admission-time execution resolution (change task 12.2)

Admission/store Red initially exposed the missing resolution boundary and the
PostgreSQL reconstruction losing a retained implementation. Green uses one
existing catalog snapshot for the complete closure and stores its exact pins
with the original Run and receipt. A deliberate second request receives the
new compatible Build/task without republishing the Flow or Configuration. A
lost-ack retry returns the first request's Work/Run/package.

The deferred-owner regression was Red because selecting an admitted candidate
required the current catalog. Green covers both a configured manual choice and
an explicit reserve, at the root and inside an actual nested Flow, with that
catalog unavailable. It asserts the persisted Build intent and unchanged
profile selection. The late-intent/provenance test was Red against the old
publication hint; Green binds the physical task/Build to the retained resolution,
including a technical retry and result restoration, and rejects substituted
provenance. No branch is executed at admission.

Fresh-profile qualification was Red when withdrawing the installed capability
still admitted a new Run. Green reuses the existing settings validator against
the resolved Build, rejects both capability withdrawal and Role deletion, and
leaves the earlier Run snapshot unchanged. The positive case keeps the original
profile contents while resolving all three candidates to the compatible Build.

Additional admission checks cover missing, ambiguous, incompatible-major,
input-contract and wider-authority installations without a partial receipt. A
deterministic catalog update makes implementation B visible after returning A's
owned view but before commit; both deferred nodes retain A, replay retains A and
a new request takes B. PostgreSQL also races independent Work/Run contenders for
one intake identity and checks one complete winning receipt and no losing Run.
A receipt recovery regression was Red when dropping/widening pins was accepted;
Green reuses the existing admitted-Flow validator. The missing-retained-command
regression was Red without a typed failure; Green returns the bounded blocker
and publishes no private inputs. These tests do not infer compatibility from
names or image tags, install a CA package, call a model or create a PR.

Run with disposable PostgreSQL, never the operator database:

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-factory --lib execution_contract_tests
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --all-features --lib \
    -- factory_admission_tests::execution_resolution \
    deferred_profile_selection_uses_its_admitted_candidates \
    missing_retained_command_implementation
OCTACITY_POSTGRES_URL=postgres://fixture:fixture@127.0.0.1:15432/postgres \
  CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-store-postgres --test factory_discovery \
    execution_resolution -- --include-ignored --test-threads=2
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-api-rest --test v1_handlers \
    logical_execution_requirements_have
```

The transport regression observes Red/Green for the closed logical requirement
on an ordinary Build binding. Runtime schema clients are generated with
`pnpm --dir ui api:generate`. This slice makes no operator-side pipeline or stand
changes: producers advertise compatible implementations in task 12.3 and the
ordinary stand journey qualifies them in task 12.5. Documentation-only changes
have no executable TDD behavior and use formatting, architecture and strict
OpenSpec validation.

Initial verification before review corrections: **361 Factory library tests,
45 profile integration tests,
553 affected application tests, 52 PostgreSQL discovery tests and 17 OpenAPI
drift tests passed**. The database suite uses two test threads to stay within the
disposable server's connection capacity. Generated API clients and UI typecheck
also passed. Broader application coverage included admission, profile selection,
commands, Codex materialization/output, node execution, capture and validation:

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --all-features --lib -- \
    factory::admission::tests factory::profiles::tests factory::commands::tests \
    factory::codex::tests factory::execution::tests::factory_node_tests \
    factory::execution::tests::factory_node_build_tests \
    factory::artifacts::tests::factory_node_capture_tests factory::validation::tests \
    factory_configuration_cqrs_tests::profile_selection
```

### Review regressions for tasks 12.1–12.2

The admission regression `missing_result_verifier_blocks_fresh_admission` was Red
because the Run was accepted without its independent verifier. Green qualifies
the complete resolved binding, including evidence tools. Profile candidates reuse
the ordinary capability owner, including the existing step-bound native-request
check; there is no second partial Role/Profile qualification loop.

`unchanged_static_compiler_can_be_admitted` was Red because compilation metadata
without a profile candidate was rejected. Green uses the existing static-command
matcher for that metadata shape as well as the ordinary command contract.

`compatible_physical_executable_repair_can_be_admitted` was Red against the old
executable digest. Green retains the new physical binding with the same published
Flow/Configuration and explicitly selected verifier. The three-candidate profile
regression also exercises a changed executable version/digest with unchanged
published Profile contents and an implicit native primary result. Explicit
independent verifiers remain exact; the implicit result follows its admitted
executor. The late-intent/provenance regression covers that new executor through
record restoration and technical retry.

The native selected-role regression was Red on old executable permissions. Green
uses the real stored Role source and ordinary materializer, preserves the exact
Profile publication, compiles the admitted executable with unchanged command
arguments and other grants, and recovers the same Job after restart. Removing or
substituting the package's logical qualification is rejected. A shared-ceiling
regression was Red when two reviewed executable versions caused rejection; Green
uses the exact original selection retained in the intent, leaves the other
version/arguments untouched and never merges their authority.

The OpenAPI drift test was Red for the undocumented blocker codes. The public
Console client test was Red when those codes yielded an empty issue list, and
the HTTP-to-message test was Red when only a raw code was visible. Green keeps
bounded definition/node coordinates, drops unknown/private payload fields and
shows EN/RU recovery guidance. These tests use the existing error view; they do
not implement the incompatible-update workflow of task 12.4.

Focused commands (all Cargo checks use debug information and incremental
compilation disabled to bound local disk use):

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
cargo test --locked -p octacity-server-factory --lib execution_contract_tests
cargo test --locked -p octacity-server-application --all-features --lib -- \
  factory_admission_tests::execution_resolution \
  selected_role_materializes_its_admitted_executable
cargo test --locked -p octacity-server-api-rest \
  --features octacity-server-application/test-support --test v1_handlers openapi_drift::
pnpm --dir ui exec vitest run src/api/client.test.ts \
  src/shared/IssueSnapshotProblems.test.tsx \
  src/features/factory/FactoryPublication.test.tsx \
  src/features/issues/IssueExecutionSnapshots.test.tsx
```

The normal affected application suite above also includes profile authoring
(`factory_configuration_cqrs_tests::profile_selection`). Regenerate the Console
API with `pnpm --dir ui api:generate`; using `OCTACITY_OPENAPI_SCHEMA_FILE` with the
same Rust `export_openapi` example is an equivalent supported generation path.
No stand rebuild, model execution or PR publication is needed for these checks.

Observed after the review corrections: **362 Factory library tests, 45 profile
integration tests, 582 affected application tests, 52 PostgreSQL discovery tests,
18 OpenAPI drift tests and 104 Console tests passed**. API generation, UI
typecheck and ESLint passed. PostgreSQL used a disposable task-owned server and
two test threads; that server was removed after verification.
Full-workspace Clippy (`--all-targets --all-features -- -D warnings`), Rust
formatting, architecture checks, strict OpenSpec validation and `git diff --check`
also passed. Documentation-only edits have no executable TDD behavior.

### Persisted execution availability (tasks 12.1–12.2, second review)

The native prerequisite regression first admitted a data-only Flow even though
its newly resolved compiler required Task Context (Red). Admission now checks
that prerequisite against the original node and shares the same native
prerequisite owner with authoring, including scoped-validation support (Green).
The accepted earlier Run remains byte-for-byte unchanged.

The real stored Role source/materializer regression first returned generic
`Unavailable` when only a different native implementation was installed (Red).
It now retains `RetainedExecutionUnavailable`, compiles nothing and never selects
that replacement (Green). A missing immutable Build version has the same bounded
classification for a qualified Run; a temporary storage outage remains transient.
The positive branch still materializes and restores the original admitted Job.

The worker regression uses the real reconciler, Flow/node owners, durable Store
contract and authorized `GetFactoryRunQuery`/node diagnostic queries. Initially
its missing implementation only incremented the worker failure counter (Red).
Now it commits an availability wait without changing the attempt, frozen input,
execution pins or reservation. Repeated passes and a replacement worker do not
append duplicate waits. Restoring the exact implementation clears the current
wait; historical usage waits cannot keep a resolved availability cause alive.
The fixture separately verifies that a storage outage creates no such proof.

The PostgreSQL regression restarts the Store and reads the Run summary through
its public discovery port. After adding checkpoint storage, this test still
returned no cause: the SQL discovery view omitted it (Red). Migration 0123 extends
that existing view, so the same cause reaches both Run detail and paged summaries
(Green). A forged wait for another attempt is rejected without changing the Run.
No new table or diagnostic journal is introduced.

The OpenAPI test was Red for the undocumented diagnostic property. The Console
regressions were Red because the Run details HTTP response and the exact node's
wait reason rendered no explanation. Green shows the bounded retained-environment
cause, the logical step and its exact diagnostic link, without labeling the Run
as successfully completed or exposing execution inputs.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
cargo test --locked -p octacity-server-application --all-features --lib -- \
  every_profile_candidate_is_resolved_before_later_selection \
  selected_role_materializes_its_admitted_executable \
  reconciler_retains_missing_execution
OCTACITY_POSTGRES_URL=postgres://fixture:fixture@127.0.0.1:15432/postgres \
  cargo test --locked -p octacity-server-store-postgres --test factory_discovery \
  execution_resolution -- --include-ignored --test-threads=2
cargo test --locked -p octacity-server-api-rest --test v1_handlers -- \
  run_details_contract_carries openapi_drift factory_run_detail_returns_safe
pnpm --dir ui api:generate
pnpm --dir ui exec vitest run src/shared/FactoryRunSummary.test.tsx \
  src/features/factory/FactoryRunDiagnostics.test.tsx
```

These tests use disposable PostgreSQL and local owner fixtures; they do not
modify the operator stand, call a model or create a PR. Documentation changes
have no executable behavior and use formatting/architecture/OpenSpec checks.

Verification after these corrections: **753 affected application tests, 53 real
PostgreSQL discovery tests, 20 OpenAPI/Run-detail tests and 68 Console tests
passed**. A final 20-test node/reconciler regression pass also covers restoration
from the historical terminal-usage wait after the availability correction.
Workspace Clippy (`--all-targets --all-features -- -D warnings`), Rust formatting,
Console TypeScript/ESLint, architecture and strict OpenSpec validation passed.

The production-budget check first failed at 1,639,651 JavaScript bytes and
1,728,268 total static bytes, and its old numeric fixture also disagreed with the
checked-in policy. The reviewed aggregate ceilings now allow 1,640,448 and
1,729,024 bytes respectively (3 KiB above the prior policy). The fixture asserts
these explicit ceilings and independently rejects another 1 KiB beyond its
boundary case; all 27 catalog/architecture tests, including a real production
build, pass. Entry, CSS and asset-count limits retain their existing bounds.

### Control and completed-Build recovery regressions (tasks 12.1–12.2)

The existing reconciler-to-Run-details regression was extended through a real
`CancelFactoryRunCommand`. With an unresolved implementation wait, accepting the
command kept the Run `waiting` but erased its diagnostic (Red). Green uses
`FactoryLifecycleCheckpoint.advance` in both technical node progress and the
common control owner. Advancing a journal version carries current wait metadata;
only an execution observation of recovery or termination removes it. The test
also asserts unchanged attempt history and budget reservation. The PostgreSQL
regression independently observed the same loss through `apply_factory_run_control`
and `factory_run_summary`; Green preserves the reason after Store restart and
replays a lost control acknowledgement without another mutation.

The retained-output regression starts from an already accepted, successful
ordinary Build A, its immutable Job program and the original saved Role package
where selected.
Reading with A succeeds. Replacing the installed inventory with B initially
returned generic `Invalid` (Red). Green returns `RetainedExecutionUnavailable`
for the exact saved implementation, for both selected Role and static Codex
execution. Restoring A reads the same verified result; the Run journal is unchanged
through these reads. The fixture uses public admitted-Flow/package builders and
the real Codex reader over the existing Build/Artifact ports. It does not rewrite
an intent or fabricate a replacement package. An absent explicitly selected Role
package remains invalid retained data; storage failures retain their existing
transient classification.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
cargo test --locked -p octacity-server-application --all-features --lib \
  reconciler_retains_missing_execution
cargo test --locked -p octacity-server-application --all-features --lib \
  accepted_build_outputs_keep_the_missing
OCTACITY_POSTGRES_URL=postgres://fixture:fixture@127.0.0.1:15432/postgres \
  cargo test --locked -p octacity-server-store-postgres --test factory_discovery \
  missing_execution_checkpoint -- --ignored
```

The expanded regression pass covers Codex output/package/MCP reconstruction,
node reconciliation, cancellation, retry, HumanGate and profile-selection control
paths. PostgreSQL checks additionally cover control recovery, fencing, replay and
common Run journal transitions against a disposable database. These corrections
require no additional wire fields, database schema or runtime selection rules.
Documentation-only edits use architecture and strict OpenSpec checks rather than
an executable TDD cycle.

Verification for this follow-up: **172 affected application tests and 23 real
PostgreSQL tests passed** (18 Run discovery/control/journal tests and 5 Flow
management tests). Workspace Clippy with all targets/features and `-D warnings`,
Rust formatting, architecture and strict OpenSpec validation passed.

### Materialization, command outputs and cancellation recovery (tasks 12.1–12.2)

Four further regressions exercise the existing native materialization,
retained-output and reconciler/discovery boundaries:

- Static Codex materialization without a selected Role initially returned
  `Invalid` when A was absent and only B remained (Red). The corrected path
  returns `RetainedExecutionUnavailable` before publishing private inputs.
- Reading an accepted ordinary command result under inventory B initially lost
  the cause as `Invalid` (Red). Dispatch and retained observation now share the
  catalog's retained-implementation lookup. Restoring A reads the same verified
  result without mutating the Run journal.
- A confirmed missing immutable Build context initially appeared as a transient
  `Unavailable` error for a qualified command (Red). The shared Codex/command
  classification retains the implementation blocker while genuine storage
  outages and unqualified exact intents keep their existing transient behavior.
  Every rejected materialization leaves private input publication empty.
- A first missing-implementation error during cancellation initially incremented
  the reconciler failure count without saving a cause (Red). The regression
  follows reconciler → lifecycle checkpoint → authorized Run details, repeats
  with a fresh worker, restores the implementation while stopping remains pending,
  removes it again, then supplies a verified stop receipt. It requires a durable
  bounded reason, unchanged attempt and budget reservation during the wait,
  clearing the current reason on recovery, terminal cancellation only after the
  receipt, and exactly seven measured tokens charged once. Semantic result
  observation is forbidden after cancellation is accepted.

Run each command before its corresponding implementation correction to observe
Red, then after the correction to observe Green:

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
cargo test --locked -p octacity-server-application --all-features --lib \
  static_codex_materialization_preserves
cargo test --locked -p octacity-server-application --all-features --lib \
  factory_command_output_source_tests
cargo test --locked -p octacity-server-application --all-features --lib \
  factory_command_materializer_tests
cargo test --locked -p octacity-server-application --all-features --lib \
  cancellation_retains_its_first_missing
```

These corrections reuse the existing lifecycle checkpoint and wire diagnostics;
they add no recovery service, replacement selection or database schema. Document
and design edits have no executable behavior and use the repository validation
checks rather than a separate TDD cycle.

Observed Green: static Codex regression **1 passed**; command output suite
**31 passed**; command materializer suite **10 passed**; cancellation regression
**1 passed**. The combined affected application pass finished with **239 passed**.
Disposable PostgreSQL execution-resolution, control and journal tests finished
with **18 passed**. Workspace Clippy (`--locked --workspace --all-targets
--all-features -- -D warnings`), `cargo fmt --all --check`,
`python3 tools/check_architecture.py`, strict OpenSpec validation and
`git diff --check` passed. The disposable PostgreSQL container was stopped.


### Runtime dispatch and phase-pool dependency resolution (tasks 12.1–12.2)

The production registry regression initially lost the bounded cause for both
observation and cancellation when either the exact executable registration or
the retained command task policy was absent (Red). Green uses the common
`FactoryNodeExecutionRequest.missing_execution_error` classification at both
selectors. A replacement executor must never run; the same missing selections
without a logical qualification retain their existing invalid-request class.
The existing reconciler/discovery cancellation regression verifies that the typed
cause reaches the lifecycle checkpoint and Run details until recovery or a
verified stop receipt.

The phase-pool regression initially selected A and rejected B even though the
new Run retained B (Red). Green derives both published and authoritative queue
capabilities from the Run's exact pin. The test covers static and profile-selected
steps, A and updated B Runs, and an independent exact capability with the same
identity. Missing that independent requirement or presenting the wrong physical
version still blocks selection. The published graph/settings and admitted pins
remain unchanged; no current catalog is needed to select the queued work.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
cargo test --locked -p octacity-server --all-features --lib \
  missing_retained_runtime_dispatch
cargo test --locked -p octacity-server-application --all-features --lib \
  phase_pool_uses_each_runs_resolved
```

Both commands were observed failing on their behavioral assertions before the
corresponding correction, then passing after it. Documentation-only updates use
architecture/OpenSpec validation; they have no separate executable TDD cycle.

Verification after these corrections: **240 affected application tests, 66
production runtime tests, 8 common-store phase-pool tests and 18 real PostgreSQL
recovery/control/journal tests passed**. Workspace Clippy (`--locked --workspace
--all-targets --all-features -- -D warnings`), `cargo fmt --all --check`,
`python3 tools/check_architecture.py`, strict OpenSpec validation and
`git diff --check` passed. The disposable PostgreSQL service was stopped.


### Retained manual profile choices in Run discovery (tasks 12.1–12.2)

Run discovery and runtime now share `qualify_candidate`. A qualified Run offers
its original candidates from retained bindings, independently of the current
catalog; no replacement profile is adopted. Discovery skips that catalog when
all declared profile candidates are qualified. Ordinary exact profiles retain
their existing current-capability checks, and every offer still passes the
shared deadline, cancellation, pending-control, cycle and commitment checks.
Selecting a profile is durable intent and grants no native execution access.

The public query/control regression initially returned **0 candidates instead
of 3**, although the backend accepted the exact saved profile (Red). Green returns
the three retained candidates and keeps the accepted profile in `pending_control`.
It uses the real node owner, authorized paged profile diagnostics and the existing
management control use case over a Run with admission-time bindings and an empty
current catalog. No private profile or input content enters the projection.

```sh
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
cargo test --locked -p octacity-server-application --all-features --lib \
  manual_discovery_keeps_admitted
```

The command was observed failing on the behavioral candidate-count assertion
before the correction and passing afterward. Documentation-only edits use the
repository validation checks rather than a separate executable TDD cycle.

Verification: **43 affected profile diagnostics, manual/deferred selection,
control and Signal application tests passed**. Workspace Clippy (`--locked
--workspace --all-targets --all-features -- -D warnings`), Rust formatting,
architecture, strict OpenSpec validation and `git diff --check` passed. The
correction changes no wire fields, client schema or database representation.


### Installer-owned current implementations (change task 12.3)

The public-boundary Red/Green sequence covers the ordinary installation and
Project authoring queries. Red exposed lost logical bindings, rejection of an
unchanged Profile after worker replacement, disclosure of retained workers as new
command choices, and missing logical references in discovery. Green preserves
exact Profile bytes while resolving the current qualified implementation. Example
resolution uses that same path; its structural validation preserves Project,
model, protocol, budget and permission boundaries.

Installer Red also showed that a rebuilt guest manufactured Runtime/model
variants, including after an earlier instruction-contract transition, and that
Tester bootstrap publication changed its immutable request after a worker update.
Green excludes physical coordinates from these identities, creates missing seeds
only, retains earlier native compilers and keeps one current declaration. Source-free
worker replacement preserves its original mode. A changed public CA creates a new
guest archive directory without overwriting the admitted archive or receipt.
A separate executable-revision regression verifies stable model contracts and
shared Tester identities, including executor-owned inventory metadata; arbitrary
model parameters and independent references remain exact. Verification-command
regressions retain exact native inventory producers while their logical policy
ignores only that producer’s physical revision. A program-only correction on the
same Build retains both native executor hashes under the same logical contract,
so offline installation can still select its current implementation uniquely.

Native file-loader Red rejected the new declaration and later accepted ambiguous
current declarations until startup. Green derives output/permission facts in
Rust and validates a unique native selection during offline parsing. A
Python-installer → native-loader regression qualifies the actual standard model
catalog, including writable capture, private test inventory and shared Tester
modes, without a model invocation or disposable services. Declarations for native
implementations retired by current protocol/plugin qualification are removed from
the active projection; the original catalog remains retained evidence.

Admission regressions distinguish executor-owned evidence from exact independent
outputs when the executable changes, retain explicit primary verifiers, and cover
plain native results on an MCP-capable compiler without weakening selected MCP
verification. Replay keeps the original Run and resolution in every case.
Project Runtime settings also retain their original version and contents while
projecting only their existing executable grant and argv onto a qualified revision.

```sh
python3 -m unittest discover -s tools/tests -p test_factory_delivery_setup.py
python3 -m unittest discover -s tools/tests -p test_factory_stand_triage.py
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --lib factory_execution_bindings_tests
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --lib execution_resolution
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --lib example_resolution_uses_current_worker_without_republishing_selected_agents
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server --lib factory_profile_file_tests
```

These are installer/catalog and execution-contract regressions. The ordinary
stand/model/PR journey remains task 12.5; the Console action for incompatible
contract adoption remains task 12.4. Documentation has no executable behavior;
its checks are architecture, OpenSpec validation and whitespace.

Observed verification for 12.3: the tools integration run passed **723 tests**
(47 existing environment-dependent skips); the final installer regression run
passed **32 tests** with one existing skip; final stand recovery (20) and triage
installation (15) regressions also passed. Factory core (363), Store (140),
Role/Profile contracts (45), application profile discovery (120), admission
(160), presets (32), native file installation (15), REST roles (17), OpenAPI drift
(18) and affected Console unit tests (25) passed. Workspace Clippy with warnings
denied, API generation, Console typecheck, Rust formatting, architecture, strict
OpenSpec validation and whitespace checks passed. No live stand/model/PR
qualification was performed for this slice.


### Reviewed incompatible dependency adoption (change task 12.4)

The ordinary Flow editor is the test boundary. Console Red first showed that no
update action existed. Subsequent Red/Green cases cover changed installation
metadata, ambiguous target selection, all AI candidates with unchanged settings,
explicit adoption of an incompatible published profile, producer schema/evidence
connections, obsolete grants shared by another step, same-executor argv projection,
independent unsaved process forms, and retained deliberate manual budgets. A
schema-reference-only command uses the existing registry without copying a schema.
Compatible physical rebuilds, missing/unrelated targets, cancellation, delayed
reads and concurrent edits preserve the original draft and start no publication
or execution. Profile and command labels expose logical contracts rather than
physical worker coordinates.

The profile-adoption regression includes two equally named published versions:
the server accepts only one. Red offered both without qualification; Green shows
each exact ID and server compatibility, disables the rejected option and retains
explicit selection and draft application. Picker regressions cover EN/RU pending
and failed reads with retry, an unavailable executor, a late response after a
target change, and a successful response carrying a different contract. These
checks use the existing side-effect-free binding-resolution endpoint; they do not
publish a Profile, change Configuration or launch a pipeline.
The measured profile-check controls add 1,784 JavaScript bytes over the prior
controls with the same EN/RU catalogs. The final bundle measured 1,665,305
JavaScript bytes and 1,753,922 total bytes. Its reviewed allowance adds only
2 KiB to the aggregate JavaScript/static ceilings (1,665,536 / 1,754,112);
entry, CSS, asset-count and dependency limits are unchanged. The synthetic
boundary regression still rejects an additional KiB beyond those ceilings.

```sh
pnpm --dir ui exec vitest run src/features/factory/PipelineDependencies.test.tsx src/features/factory/ProfileCandidatePicker.test.tsx src/features/factory/CommandStep.test.tsx
pnpm --dir ui exec playwright test tests/browser/factory-setup.spec.ts
pnpm --dir ui test:unit
pnpm --dir ui typecheck
pnpm --dir ui lint
pnpm --dir ui format
```

The existing EN/desktop and RU/390px authoring journeys now install a different
logical major in their authorized discovery fixture after authoring through UI.
They open a grouped review, inspect schema/access changes, exercise keyboard focus
and Escape cancellation, reopen, apply and submit the new draft through normal
validation. They assert that dependency review makes no publication or execution
requests. Browser Red exposed horizontal overflow in exact metadata and disabled
read-only fields trapping focus; Green reuses wrapped metadata and the shared
overlay's semantic tab stops, including accessible details summaries. The first
browser attempt lacked the matching headless executable; that environment failure
was not counted as Red. Installing the locked Playwright browser restored the
same ordinary journey.

The production-bundle test separately observed Red at 1,658,448 JavaScript bytes
and 1,747,065 total static bytes. This feature's reviewed allowance adds only
20 KiB to each aggregate ceiling (1,660,928 / 1,749,504). The synthetic boundary
still rejects an additional KiB; entry, CSS, asset-count and dependency limits are
unchanged. No new REST endpoint, wire field, package or storage owner is added by
12.4; the generated discovery references from 12.3 are reused. The live ordinary
stand integration is recorded in [task 12.5's report](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-12.5.md). Documentation-only updates have no
executable TDD behavior and use the architecture/OpenSpec/whitespace checks.

Observed 12.4 verification: **17 dependency-editor regressions**, the affected
logical-command label case and all other Console tests passed in the full
**1324-test / 149-file Vitest run**. All **47 script tests** passed, including the
actual production build and near-ceiling rejection. The extended setup journey
and affected definition/process/profile/action journeys passed **23 browser
cases**, including both languages and narrow layouts. TypeScript, full ESLint,
Prettier, frontend bundle/architecture checks, repository architecture, strict
OpenSpec validation and whitespace checks passed.

The broader definition journey initially exposed four stale assertions expecting
a manual budget fieldset to be visible while automatic calculation intentionally
keeps it collapsed. The same failure was reproduced with the original overlay
helper. That test now checks the visible execution-limits section, retained
automatic mode and exact submitted Flow budget; production Configuration behavior
was unchanged. Tests use authorized finite API fixtures, with no live stand,
credential, model call or provider effect. The normal native journey stays 12.5.


### Review corrections for tasks 12.3–12.4

The installer regression first observed Red after changing a verifier timeout:
the current declaration list grew instead of advertising a transition of the
same logical commands. It covers ordinary and UI verification plus an imported
named test pack. Green keeps identities stable, changes the policy fingerprint
and native program references, and preserves the previous validators and author.
Physical program generations remain exact retained implementation details.

The public agent-binding regression retains the previous executable/compiler
alongside a new executable on the **same Build**. Its fixture explicitly checks
that the original Profile qualifies against the current capability before
querying discovery. Red still returned `profile_incompatible`; Green selects
the capability's current native compiler directly. The published Profile and
store mutation counters remain unchanged, and the previous binding stays
available. Example resolution reuses the same native binding constructor.

```sh
python3 -m unittest discover -s tools/tests -p test_factory_delivery_setup.py
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --lib public_agent_binding_chooses_the_current_executable_on_the_same_build
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --lib factory::profiles::tests
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --lib factory::authoring::factory_presets::tests
```

Documentation describes these selection and policy rules; it has no executable
behavior for TDD. Architecture, strict OpenSpec validation and whitespace checks
validate the documentation changes. These regressions do not invoke a model or
publish a PR; the ordinary live-stand qualification remains task 12.5.


Observed regression results: delivery setup **34 tests** (one existing skip),
triage installation **15**, stand recovery **20**, application profile discovery
**121**, preset authoring **28**, execution resolution **7**, and native file
installation **15** passed. Both new regressions were observed failing before
the corresponding implementation fix and passing afterwards.


### Retained command visibility after a policy update

The regression boundary is the actual Python installer output → strict native
file installation → authorized `GetFactoryAuthoringCapabilitiesQuery`. It reuses
the native source-free installation fixture and Rust's canonical observation
schema service result, without Docker, credentials, models or another harness.
Ordinary and UI verification commands are installed at elapsed budgets 100000
and 80000 ms. The old native programs stay installed. A separate exact Build
sharing the earlier tool/policy must also remain an ordinary authoring choice.

Red exposed nine commands instead of the four current verifiers plus the
independent exact Build. Green records explicit history-only native selections
in the installation catalog and carries their exclusion through the authorized
projection. It filters commands and verification-runner choices without guessing
relationships from physical identities or hash suffixes.

A second variant filters out the current incompatible plugin through the actual
runtime-catalog projection. Red restored five old/exact choices instead of only
the independent Build. History-only metadata is now independent of current
contract declarations, so an unavailable replacement cannot revive an old choice.
Core Red/Green cases reject contradictory current/history-only qualification in
either registration order, including direct registration of an already qualified
native contract, and preserve an exclusion when native metadata leaves
and later re-enters the qualified catalog. Visibility metadata does not require
that old native references remain authoring-qualified.

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server --lib factory_profile_file_tests
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-factory
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test --locked -p octacity-server-application --lib factory::authoring::factory_presets::tests
python3 -m unittest discover -s tools/tests -p test_factory_delivery_setup.py
```

The complete native-selection regression installs independent compilers sharing
Build/tool/model but using different plugins or different static task digests.
Red hid those independent choices when retiring only one native; Green uses the
compiler-owned complete selection, including its plugin and static task.

The real-installer AI regression publishes Profile A, changes the native Coder
instruction policy and installs B. Its initial A binding must work. Red then
resolved A as an exact execution with no logical contract despite its history-only
marker. Green removes A from capability discovery, rejects its new manual binding
and keeps the original Profile readable without mutations. The ordinary example
resolver has its own Red/Green boundary: the same existing Profiles construct a
Flow before retirement and return bounded diagnostics afterwards. Neither path
may silently fall back to the historical compiler.

These checks cover authoring visibility and native retention. Normal dispatch and
admitted Run pins keep their installed implementations. The correction adds no
REST field, UI filtering workaround, publication, migration or replacement graph.
Documentation has no executable TDD behavior; architecture, strict OpenSpec and
whitespace checks validate these prose changes.


Observed verification: the native file suite passed **17 tests**, including both
public discovery variants; Factory core passed **366 unit tests** and its contract
and doc-test suites. Profile discovery (**121**), preset authoring (**29**),
execution resolution (**7**), delivery setup (**34**, one existing skip) and triage
installation (**15**) passed. The regression's observed Reds were **9 vs 5**
commands with a qualified replacement and **5 vs 1** without it; both are Green.

Workspace Clippy (`--all-targets --all-features -- -D warnings`), Rust formatting,
repository architecture, strict OpenSpec validation and whitespace checks passed.

### Backend startup failure and retained guest recovery

Regression coverage uses the existing lifecycle, ordinary Build adapter, Flow
owner/summary, Console, and installer boundaries. Observed Red/Green:

- `backend_start_failure_retains_proof_that_no_task_was_started`: Red lacked a
  durable startup fact; Green retains measured preparation time without leaking
  the private registry diagnostic or claiming a Running task. A second Red/Green
  covers EOF before runner hello; redacted stderr and cleanup wrappers preserve
  the supervisor's known pre-task phase. Partial task-command delivery is excluded.
- `preparation_failure_uses_agent_proof_without_requiring_model_artifacts`: Red
  waited for unavailable reports; Green returns a technical stop. Missing event
  pages and earlier retries still cannot establish zero model consumption.
- `environment_startup_cause_survives_the_owner_journal_and_run_details`: Red
  lost the cause at the Flow owner; Green retains it through stop restoration and
  the public Run summary.
- `FactoryRunSummary.test.tsx`: Red displayed generic missing metadata; Green
  explains that the environment and task did not start, in EN/RU.
- `test_environment_update_restores_retained_images_for_saved_runs_after_cache_loss`:
  Red restored only image B, losing A after cache reset; Green imports both
  original archives without rebuilding either image.

Run the focused suites with:

```sh
cargo test --locked -p octacity-lifecycle --lib
cargo test --locked -p octacity-server-application --lib factory_node_
cargo test --locked -p octacity-job --lib preserves_backend_cancellation_and_timeout_as_job_outcomes
cargo test --locked -p octacity-server --lib compatible_guest_worker_update_reuses_the_published_delivery_profile
python3 -m unittest tools.tests.test_factory_delivery_ui tools.tests.test_factory_stand_triage
pnpm --dir ui exec vitest run src/shared/FactoryRunSummary.test.tsx
```

The saved-Profile characterization passes the real Python Delivery installer
catalog through native Rust installation and public Profile binding resolution.
A compatible worker replacement preserves the saved Profile and logical contract
while resolving its new physical Build. This focused check does not execute a
changed AI guest or repeat the live draft-PR journey from task 12.5. Existing
Run admission/replay tests separately cover freezing the selected Build.

The publication regressions additionally cover:

- An already-current saved Build alongside a second implementation of the same
  logical contract: publication rejects the ambiguity instead of deferring it to admission.
- A missing Work task Context before and after physical replacement: both report
  `/context_binding/work_task`, without unavailable-environment guidance.
- Scoped caller/runner and protected author publication with only the current
  implementation metadata installed. Replacing just the scoped runner also passes;
  the published graph retains its original bindings.
- Verifier-only replacement with the old verifier metadata absent: the public Flow
  validation query still rejects an inventory containing additional protected tests
  when the current verifier does not support them. Plain-author inventories and
  supplement-capable verifiers remain accepted; expired input retention still blocks.
- Flow publication, Configuration validation and versioned publication, then
  admission through the returned Configuration version. The retained Run must
  reference that exact published Flow, preserve the selected profiles and pin the
  current implementation. Replaying the admission retains one Work/Run pair.

The in-memory policy fixture supplies the independent policy owner's retained
contents. The new Configuration version itself is written only by the ordinary
publication command; it is never inserted by the seed helper.

Run these without starting a stand pipeline:

```sh
cargo test --locked -p octacity-server-application --lib execution_resolution
cargo test --locked -p octacity-server-application --lib verifier_only_replacement
```

## Cancellation with missing accounting and Issue admission limits

The cancellation regressions exercise the ordinary Build executor and fenced Run
owner. Red: stopped Jobs with unavailable aggregate usage remained waiting,
without a stop receipt. Green: explicit cancellation retains an incomplete-usage
receipt, closes the Run, releases active capacity, and preserves unknown cost
through restart/replay. The same owner contract runs against memory and disposable
PostgreSQL; running Jobs remain waiting and no semantic result is parsed.

The Issue publication regression fills Configuration capacity through normal
admission. Red: the next launch returned a generic conflict with no retained
explanation. Green: it remains pending with the exact `run_limit` observation;
a read returns the same explanation without creating Work/Run. A separate race
was Red because association retained an obsolete blocker. Green: association wins
both an earlier blocker and a delayed failed-publication observation. PostgreSQL
also verifies restart, security partition and monotonic diagnostics without
changing the frozen request or Issue revision. HTTP checks the 202 resource against
OpenAPI. UI regressions cover confirmation and read-only history, plus explicit
unknown usage in cancelled Run details.

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-application --lib issues::tests::issue_tests::execution
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-application --lib factory_node_cancellation
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-application --lib node_build_executor_cancellation
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-api-rest --test v1_handlers issue_execution_http
pnpm --dir ui exec vitest run src/shared/FactoryRunSummary.test.tsx src/features/issues/IssueExecutions.test.tsx
```

With `OCTACITY_POSTGRES_URL` pointing only at a disposable service:

```sh
cargo test --locked -p octacity-server-store-postgres --test issue_execution execution_blocker_survives_restart -- --ignored
cargo test --locked -p octacity-server --test factory_configured_flow configured_effectful_cancellation_retains -- --ignored
```

A delayed-publication HTTP regression was Red because the pending response dropped
the owned publication future before it could freeze source inputs. Green keeps
that task alive under the original Project preparation time bound: the initial
response is 202, and a later read returns the admitted association without a
second publication request. This changes neither frozen inputs nor retry keys;
process restart still requires explicit replay of the retained request.

The late-error follow-up uses a notification-controlled HTTP fixture: return 202,
release the failing publisher, then read the original request. Red: its failure
was discarded with the detached task result. Green: GET retains `failed` with
`invalid_request`. The deadline test uses paused Tokio time, advances the existing
publication bound and verifies `failed / timed_out` on GET; Red had no retained
reason. Neither test waits five real minutes or copies private error text. The
same read contract validates against OpenAPI. UI regressions refresh pending Issue
history after an error or timeout and assert an actionable reason without calling
publication. Internal diagnostics use the original scoped request owner; an
admitted association wins late errors and sealed inputs remain unchanged.

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-api-rest --test v1_handlers issues::executions::preparation
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-application --lib failed_preparation_diagnostics
pnpm --dir ui exec vitest run src/features/issues/IssueExecutions.test.tsx
```

## Repeated resume during owned preparation — 2026-11-21

The regression uses real HTTP handlers, Issue publication, Project text intake and
in-memory persistence, with only VCS resolution held behind a notification. The
initial POST returns 202 while the first owner is blocked. An identical POST with
the original confirmed inputs and idempotency key must return the same pending
request without a failure. Red retained `failed / conflict` on this second POST.
Green returns pending without that false failure; releasing VCS admits the original
request, and subsequent replay returns the same Work/Run association. The public
Factory discovery query verifies exactly one Run and its corresponding Work ID.
No new execution is created on resume. Genuine changed-input conflicts still use
the ordinary conflict path; both memory and PostgreSQL use the shared lease rule.

The Russian operator guide now distinguishes an in-memory confirmation from
read-only server history: leaving or reloading the Issue card loses the local
continuation. Inspect another Run in a separate tab; history refresh does not
resume preparation. Exact API replay requires the retained original body,
`If-Match` and `Idempotency-Key`, rather than a reconstructed key.

Red/Green command (first failed on the false conflict, then passed):

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-api-rest --test v1_handlers resuming_owned_issue_preparation
```

HTTP regression command (28 passed):

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-api-rest --test v1_handlers issues::executions
```

Additional regressions passed: 29 Project text tests and 109 application Issue
execution tests. Reproduce with the same Rust profile environment:

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-application --lib project_text
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-application --lib issues::tests::issue_tests::execution
```

Clippy passed for store, application, PostgreSQL and REST with all features, all
targets and `-D warnings`; Rustfmt and whitespace checks also passed. No UI source
or public response schema changed in this follow-up. Documentation-only edits were
reviewed against the existing in-memory confirmation behavior; executable TDD does
not apply to those edits. The operator stand was not updated by these checks.

## Preparation generation fencing — 2026-11-21

The HTTP regression uses the real Issue publisher and Project text intake with a
controlled trusted clock and two blocked VCS resolutions. After moving beyond the
first lease, the second request owns a new generation. Releasing the old resolution
must leave the second pending without a false failure; releasing the second admits
one original Work/Run. Replay returns that same association, and public Factory
discovery verifies a single Run with the matching Work ID. Both a stale ownership
conflict and a late VCS dependency failure are covered without waiting 30 seconds.
Red retained `failed/conflict` from the old attempt. Green preserves the current
receipt and admits exactly one Work/Run.

The PostgreSQL regression first reproduced the independent storage race: an old
generation was Applied despite a newer lease. Green rejects that observation as
Replayed, accepts the current generation's real failure, then preserves that exact
reason across restart and a later old-generation timeout. Both generation check
and mutation hold the same reservation lock; a read followed by an unfenced write
is not sufficient. No database migration, additional queue, public response field
or browser setting was added.

Red/Green commands (Rust commands use the reduced-debug profile):

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-api-rest --test v1_handlers superseded_issue_preparation
# OCTACITY_POSTGRES_URL must point only at a disposable PostgreSQL service.
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-store-postgres --test issue_execution preparation_diagnostics_are_fenced -- --ignored
```

Validation: 29 HTTP Issue execution tests, 109 application Issue execution tests
and 29 Project text intake tests passed. Clippy passed for store, application,
PostgreSQL, REST and the server with all features/all targets and `-D warnings`;
Rustfmt and whitespace checks passed. Documentation edits have no executable
behavior to drive with TDD and were checked against the implementation.

The expanded disposable PostgreSQL `issue_execution -- --ignored --test-threads=2`
run passed 37 tests, including generation fencing and diagnostic restart/scope
contracts. Two unrelated historical-schema fixtures failed before reaching Issue
publication: `classification_metadata_upgrade_keeps_committed_and_rejected_legacy_receipts`
and `pipeline_status_upgrade_binds_the_original_reviewed_marker_instead_of_the_latest_head`.
They call current Factory configuration publication on schema versions 115/77;
the unchanged publication path queries the later `factory_flow_definitions.deleted`
column. The database log confirms `column "deleted" does not exist`. These failures
are not reported as passing and no unrelated migration fixture was altered here.
The disposable service was removed after verification; the operator stand was not
changed by these tests.

## Early failure during resumed preparation — 2026-11-21

The HTTP regression starts with an ordinary VCS dependency failure and waits for
its persisted `unavailable` reason. It repeats the same confirmed POST, delaying
the publisher's independent access check until after 202. Rejecting that check
must replace the previous reason with `invalid_request` on the same retained
Issue request. GET remains read-only and public Factory discovery remains empty:
no Work/Run is admitted by a failed early access check.

Red: the resumed task had numeric generation zero before reading the journal;
the store treated its mismatch with the retained generation as obsolete, leaving
the previous reason forever. Green: a scoped read before detaching the task binds
proven absence or the exact observed generation. Unknown state does not authorize
a write. Observed state does not grant ownership, and only reservation promotes
the invocation to Owned. The pure store policy is shared by memory and PostgreSQL;
preflight diagnostics cannot overwrite a live owner or a successor generation.

Red/Green command:

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-api-rest --test v1_handlers resumed_preparation_retains_early_failure
```

No public response change, database migration or UI setting is required. The
operator guide describes replacing the old stopped attempt's reason after refresh
and immediate errors when the initial journal read cannot complete.

Validation passed: 30 HTTP execution tests, 109 application Issue execution tests
and 37 disposable PostgreSQL contracts, including retained diagnostics and stale
generation rejection. Clippy passed for store, application, PostgreSQL, REST and
the server with all features/all targets and `-D warnings`. Rustfmt and whitespace
checks passed. Documentation changes have no executable TDD behavior and were
reviewed against the runtime boundary above.

The two previously identified historical-schema fixtures were explicitly skipped;
they still require their separate fixture repair for the missing `deleted` column.
This is not a claim that the entire historical migration suite passes:

```sh
# OCTACITY_POSTGRES_URL points only at the disposable service.
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-store-postgres --test issue_execution -- --ignored --test-threads=2 --skip classification_metadata_upgrade_keeps_committed_and_rejected_legacy_receipts --skip pipeline_status_upgrade_binds_the_original_reviewed_marker_instead_of_the_latest_head
```

The 29 Project text intake regressions also passed. The owned disposable database
service was removed after verification; the operator stand was left unchanged.


### Schema adoption and retained input blockers

Dependency-editor regression: update a command report schema through the public
**Update pipeline dependencies → Apply to draft** path. Its whole-result routing
gate, copied output and terminal must follow the new schema. The gate predicate,
mapping, independent consumer and code capture settings remain unchanged. Omitted
record view means payload, just as in the server contract. Existing Run graphs
are never rewritten by dependency adoption.

The application regression drives the real reconciler, a retained HumanGate
report with an optional `preparation_failure`, and a consumer pinned to the older
strict object schema. It checks worker → checkpoint → public Run details, no new
input/attempt/Build/result/usage, restart without repeated diagnostics, rejection
of a forged blocker and preservation through cancellation intent until confirmed
cancellation. The PostgreSQL adapter regression commits a rejected-input checkpoint
and verifies restart/public discovery using an explicitly disposable database.
Only coordinates and the expected schema reference are retained; protected data
and arbitrary exception text are excluded. Old checkpoint JSON defaults to no
input blocker. The Run overview regression checks **blocked**, exact step and
repair instructions without an invented attempt link or a generic retry prompt.

Observed TDD boundaries: dependency schema adoption and omitted payload view each
failed before the schema propagation fix; rejected input failed with a reconciler
error before checkpoint retention; the Run overview failed before blocked rendering.
Targeted commands: `pnpm --dir ui exec vitest run
src/features/factory/PipelineDependencies.test.tsx src/shared/FactoryRunSummary.test.tsx`;
`cargo test --locked -p octacity-server-application --lib factory_reconciliation_tests`;
`cargo test --locked -p octacity-server-store-postgres --test factory_discovery
rejected_input_survives_postgres -- --ignored` with `OCTACITY_POSTGRES_URL` pointing
at the disposable service. No pipeline on the ordinary stand is launched by these
checks. Documentation-only edits have no executable TDD behavior.


The PostgreSQL regression first exposed a missing public read projection even
though checkpoint persistence already worked. Migration
`0125_factory_run_input_rejection.sql` adds the optional safe field to the existing
Run discovery view; normal stand startup applies it. It creates no new table or
history owner. The regression now checks both the authoritative checkpoint and
public discovery after restart.

Measured frontend output for the combined compatibility choices, schema adoption
and input-blocker display is 1,667,720 JavaScript bytes and 1,756,337 static bytes.
The aggregate ceilings are 1,668,608 and 1,757,184 bytes (5 KiB above the preceding
baseline; entry, CSS and asset-count ceilings are unchanged). The production-build
check passes, and the near-ceiling fixture still rejects one additional KiB.


Verification after the fix: 14 reconciler, 77 Flow, 21 memory journal, 53 disposable
PostgreSQL discovery and 2 REST contract tests passed. The affected frontend
Factory/Run suite passed 580 tests; after adding the expected-schema and cancellation
instructions, all 24 Run overview tests passed again. Those two visible details
also had observed Red/Green cycles. TypeScript, ESLint, production build/bundle,
26 architecture-script tests, Rust formatting, repository architecture and
whitespace checks passed. The disposable PostgreSQL container was removed; the
ordinary stand pipeline was not launched or altered.


### Review regressions: schema repair, preview and blocked cancellation

The dependency-editor regression now covers a shared default output, an explicit
mapping per outcome without a default, mixed copied/custom outcomes, and an
already-upgraded producer with an older consumer in the same named schema
revision. The partial case starts with current producer/input schemas and older
copied outputs/terminal, including a second transparent gate stored before its
producer. It checks output-only propagation through that chain without changing
the current executor or independent consumer. All cases check the visible
**Connected schema changes** table before Apply,
including gate inputs/outputs, projections and terminals. The already-current
contract case offers schema-only repair; Cancel/reopen leaves the original draft
unchanged, then Apply changes the ordinary draft atomically. Custom mappings and
independent inputs remain unchanged. Different named schema revisions and
nonunanimous producers are deliberately not guessed into a common contract.

`blocked_run_cancellation_drains_an_active_build_before_clearing_the_reason`
starts a fan-out and an effectful Build sibling, retains a separately proven
input rejection through the public store transition, and accepts cancellation
through management commands. A waiting cancellation retains the blocker; the
verified stop commits its receipt and seven measured tokens, and only the next
pass finishes cancellation. The test checks the same attempts/Build identity,
one stop, retained reason during draining and no reason after final cancellation.
It first failed at the verified stop commit, then passed after the transition
validator allowed ordinary fenced cancellation receipts and the execution owner
kept the Run stopped during draining. Shared cancellation validation still forbids
new dispatches, inputs, attempts, results and outbox effects.

`blocked_run_cancellation_recovers_an_unavailable_executor_without_losing_either_reason`
adds a retained-executor outage during cancellation. Public Run details retain
both the input rejection and exact active attempt wait, repeated observation adds
no duplicate facts, recovery clears only the executor wait, and final cancellation
clears both current reasons. The same Build/attempt identities, one stop receipt
and seven measured tokens remain unchanged. The UI HTTP-response regression renders
these three public states and checks both notices and the exact diagnostic link.

The `narrowed` dependency-editor case models an editable draft whose node still
requests `operator-request.example` after the operator removed it from both Flow
execution and admission requests. With the executor already current, schema-only
review/apply repairs the connected schema references while preserving every node
request and both enclosing requests exactly. Cancel/reopen still preserves the
original draft. This case first failed because the hidden normalization added the
host back to the Flow request; it passed after normalizing access only for actual
executor updates. Existing executor-upgrade regressions still verify necessary
grant changes and preservation of independent grants.

Red/Green command: `pnpm --dir ui exec vitest run
src/features/factory/PipelineDependencies.test.tsx -t 'narrowed mappings'`.
Documentation-only edits have no executable TDD behavior.

The earlier cancellation regression selects checkpoints using
`current.lifecycle_checkpoint_id`, matching the public projection. Digest sort
order is not chronological; `.last()` caused a reproduced intermittent failure
and is no longer used to identify the current checkpoint.

Observed Red/Green commands:

- `pnpm --dir ui exec vitest run src/features/factory/PipelineDependencies.test.tsx
  -t 'reviews a schema revision'`: explicit/mixed outcomes failed before their
  per-outcome fix; schema-only repair and the connected preview failed before
  their implementation; the partial input-current/output-old case also failed
  before independent output repair. All six cases now pass.
- `pnpm --dir ui exec vitest run src/shared/FactoryRunSummary.test.tsx
  -t 'both retained blockers'`: failed to render the persisted executor wait in a
  stopped Run, then passed for combined notices, recovery and final cancellation.
- `cargo test --locked -p octacity-server-application --lib
  blocked_run_cancellation`: both the normal drain and unavailable-executor
  recovery journeys pass through stored diagnostics and public Run details.
- `cargo test --locked -p octacity-server-application --lib
  blocked_run_cancellation_drains`: failed at cancellation stop publication,
  then passed with the same existing Build and retained reason.
- `cargo test --locked -p octacity-server-application --lib
  reconciler_retains_rejected_input`: the current-checkpoint correction passes
  after the review reproduced a `.last()` failure.

The measured connected-schema review and repair added about 2 KiB to the Console.
Only aggregate JavaScript/static ceilings increased by another 2 KiB (7 KiB above
the original baseline); entry, CSS and asset-count limits remain unchanged. The
budget regression failed before the policy change and passes afterwards while
still rejecting an extra KiB. No ordinary stand pipeline is launched by these tests.


Final review-fix verification: 586 Factory/Run UI tests passed after partial
schema repair, combined-reason display and access-preserving schema-only repair.
The unchanged reconciler suite previously passed 16 tests. Before these fixes,
the partial UI case failed to offer a connected-schema repair, and the combined
Run overview case failed to show the unavailable executor. Both observed Red/Green
cycles used the existing public editor and HTTP-response seams. Earlier unchanged
backend coverage also passed: 77 Flow, 21 shared memory journal and 53 disposable
PostgreSQL discovery tests and 26 architecture-script tests. TypeScript, full
ESLint, frontend bundle and repository architecture checks, Rust/Prettier formatting and whitespace
checks passed. Current measured output is 1,669,806 JavaScript bytes and 1,758,423
static bytes against ceilings 1,670,656 / 1,759,232. The PostgreSQL container was
removed after testing; the ordinary stand pipeline was neither launched nor
modified. Documentation-only edits have no executable TDD behavior.

### Access-profile conflict and latest-activity regression

The public behavior boundaries are Configuration validation, manual Work
admission, reconciler-to-journal-to-Run-details discovery, and rendered Console
components. They cover both static executors and selected profile candidates.
The diagnostic contains an immutable access-profile reference, its display name,
the denied permission category and an immutable dependency reference. It does
not copy profile instructions, command arguments, credentials or protected tests.

The following focused commands were exercised red before implementation and
green afterwards:

- `cargo test -p octacity-server-factory --lib access_profile_reports_the_exact_plugin_conflict`:
  missing required identity diagnosis, followed by the exact pinned profile and
  denied plugin without widening permissions.
- `cargo test -p octacity-server-factory --lib access_profile_does_not_confuse`:
  allowing only a version probe must still reject the requested execution
  command; the public diagnostic omits both command argument lists.
- `cargo test -p octacity-server-factory --lib an_access_refusal_round_trips`:
  the retained refusal restores canonically and cannot also claim a rejected
  test result.
- `cargo test -p octacity-server-application --lib access_profile_compatibility`:
  validation and admission originally accepted the incompatible request.
  The corrected path reports the policy field and step before writing Work/Run.
  Equivalent profile-candidate conflicts produce one actionable error.
- `cargo test -p octacity-server-application --lib reconciler_blocks_a_retained_access_conflict`:
  the old path retried an executor error. The corrected path persists a stop
  without dispatch, keeps the frozen intent, projects the exact cause into Run
  details and remains stable on another reconciliation pass.
- Focused Vitest cases in `AgentActivity.test.tsx`, `client.test.ts`,
  `FactoryRunSummary.test.tsx`, `IssueSnapshotProblems.test.tsx` and
  `FactoryPublication.test.tsx` reproduced the stale terminal header, discarded
  access metadata, generic failure display and missing field navigation.
  All pass with latest-event display, a separate startup refusal, bounded public
  metadata, blocked presentation and a working access-selector target.
  A separate red/green case retains a valid policy name longer than 1 KiB.

The broad checks passed: 372 Factory core tests, 169 admission tests,
17 reconciliation tests, 47 UI script checks and 1393 Console unit/component
tests. The final added long-name case also passed in the 44-test API-client suite.
The 18 REST OpenAPI drift tests also passed. Console typechecking, linting and
production architecture/bundle checks passed.
The measured access diagnostic requires 2 KiB more aggregate JavaScript/static
budget; the entry, CSS and asset-count ceilings stay fixed. The budget regression
still rejects an additional unplanned 1 KiB asset.
Final measured output is 1,690,641 JavaScript bytes and 1,779,973 static bytes
against ceilings 1,691,648 / 1,780,736.

The repository-wide architecture check separately reports
`ARCH012_UNREVIEWED_EXTERNAL_DEPENDENCY` for the pre-existing
`microsandbox-image` dependency of `octacity-execution-microsandbox`.
This change does not add external dependencies or alter that package.
The live stand pipeline was not launched or modified. Documentation-only edits
have no executable TDD behavior.

### Retiring stale auxiliary Delivery plugin permissions

Public boundary: **Update pipeline dependencies → Apply to draft** through the
Flow editor and installed command discovery. The regression keeps `shell` as
the primary plugin while a command's auxiliary declaration adopts `codex 0.10.0`.
The old `codex 0.9.0` request must disappear from the step, Flow execution and
admission permissions without manual checkbox edits.

Red/green commands, run from `ui/`:

```sh
pnpm exec vitest run src/features/factory/PipelineDependencies.test.tsx -t 'previous auxiliary codex grant'
pnpm exec vitest run src/features/factory/PipelineDependencies.test.tsx -t 'auxiliary grant required by an unchanged profile'
```

The first regression was Red twice: a normal contract upgrade retained the old
grant, and an already upgraded command offered no applicable repair. Green
derives replaced plugin references from the selected installed declaration,
previews the permission-only repair for a current contract, and applies one local
draft change. The repair does not change executor bindings or import broader
catalog filesystem, network, secret or CPU requests. A broadened catalog mount
made that protection Red before the request-preserving repair was introduced.
The second regression was Red when an unchanged profile's explicit auxiliary
requirement was discarded, then Green with both required revisions retained.

The dependency/recovery suites pass 39 tests, including schema/time-only repairs,
independent consumers, cancellation of the preview and stale-catalog fencing.
The complete `pnpm test:unit` run passes 47 script checks and 1397 Console tests;
typechecking, linting, changed-file formatting and `pnpm build` also pass.
Source drafts remain unchanged until Apply. Existing Runs and published policy
documents are not rewritten.

The production bundle grows by 815 bytes from the preceding diagnostic build.
The measured bundle/budget regression was Red at the aggregate static limit;
the JavaScript/static allowances each gain 1 KiB while entry, CSS, asset count and
dependency allowlists stay fixed. The same regression still rejects an extra
unplanned 1 KiB asset. Documentation-only edits have no executable TDD behavior.

### Repairing auxiliary grants retained only in enclosing Flow requests

The same Flow editor regression now covers an already current command and step
with a superseded plugin retained only in execution permissions, only in admission
permissions, or in both. The UI must offer **Apply to draft**, replace the old
reference where present, and preserve an intentionally omitted grant in the other
request. The source draft stays unchanged before Apply; permission-only repairs
retain the complete non-plugin request and executor binding.

```sh
cd ui
pnpm exec vitest run src/features/factory/PipelineDependencies.test.tsx -t 'previous auxiliary codex grant'
```

Red: the three enclosing-only cases could not apply because the preview found
no update; the two existing step-residue cases passed. Green: all five cases
pass after both discovery and proposal preparation inspect step, execution and
admission requests against the selected declaration. No stand pipeline is started
by this regression.

Verification: `pnpm test:unit` passes **47 script checks and 1,400 Console tests**
across 154 test files. `pnpm lint`, `pnpm build` (including typechecking and the
existing bundle budgets), source-file formatting and `git diff --check` pass.
The live stand pipeline was not launched.

### Sibling-owned plugin revisions during dependency repair

The Flow editor regression uses two current commands that request different
immutable revisions of one auxiliary plugin. With both revisions in the enclosing
requests, discovery must report no update. With one revision manually omitted,
discovery must not propose restoring it using the sibling's legitimate revision
as an obsolete grant. Both cases were Red before consumer-aware discovery.

A third regression starts with a redundant sibling revision in the first step's
request. **Apply to draft** must remove that local residue, keep the sibling step
and both enclosing requests unchanged, and leave no further dependency repairs.
This was Red after the discovery fix: proposal preparation still used the step's
obsolete list for enclosing requests and restored the omitted grant. Green keeps
step and enclosing replacement lists separate and protects exact references
requested by sibling steps. The source draft remains unchanged until Apply.

Run from `ui/`:

```sh
pnpm exec vitest run src/features/factory/PipelineDependencies.test.tsx -t 'preserves sibling command grants'
```

The three new cases and five earlier auxiliary-grant cases pass together. The
tests use installed discovery fixtures; they do not start a stand pipeline.
The complete `pnpm test:unit` run passes **47 script checks and 1,403 Console
tests** across 154 test files. `pnpm lint`, `pnpm build` (including typechecking
and unchanged bundle budgets), source formatting and `git diff --check` pass.

### Shared permission repair across multiple selected steps

Public boundary: installed command discovery → dependency preview → **Apply to
draft**. Two current steps request the same superseded auxiliary plugin, also
present in both enclosing requests. A single application must replace it in all
four requests, keep bindings, non-plugin permissions and budgets unchanged, and
leave no further repairs. The source draft must remain unchanged before Apply.

Run from `ui/`:

```sh
pnpm exec vitest run src/features/factory/PipelineDependencies.test.tsx -t 'repairs shared enclosing plugin grants'
```

Red: all three variants lost the replacement in execution/admission permissions:
two instances of one command, separate command contracts, and reversed step order.
Green: enclosing repairs are evaluated against the completed step requests after
all local retirements. Both requests receive the replacement before their unused
old grant is removed. The three new and eight earlier auxiliary/sibling cases
pass together. Tests use local discovery fixtures and do not start a stand
pipeline. Documentation-only changes have no executable behavior to drive TDD.

Verification: `pnpm test:unit` passes **47 script checks and 1,406 Console tests**
across 154 test files. `pnpm lint`, `pnpm build` (including typechecking and
unchanged bundle budgets), source formatting and `git diff --check` pass.

### Missing retained guest archive with surviving native cache

The public `prepare_guest_image` boundary now covers a removed archive for both
the current guest and an older guest retained alongside a new trust anchor.
Red: both cases raised `retained triage guest archive is absent` before native
cache verification. Green: Microsandbox resolves the original pinned reference;
the installer verifies its digest and platform, preserves the retained receipt,
and neither rebuilds the historical image nor fabricates an archive.

```sh
PYTHONPATH=tools:tools/tests python3 -m unittest \
  test_factory_stand_triage.FactoryStandTriageTests.test_missing_retained_guest_archive_recovers_the_exact_cached_image \
  test_factory_stand_triage.FactoryStandTriageTests.test_missing_retained_archive_reports_unavailable_cache_without_exposing_native_output
```

The second Red/Green regression covers a failed native resolution and a timeout.
Both report the absent archive and exact reference without forwarding the native
stderr canary or selecting another image. Existing archive imports still use the
private-file and disk-capacity checks. Retained archives are durable replay inputs
and must not be deleted by age. Documentation-only edits have no executable TDD
behavior.

Verification passed 55 triage/recovery/cache-cleanup tests and 25 launcher/runbook
checks (3 platform/environment skips), plus Python compilation and
`git diff --check`. The operator recovery restored the original immutable native
references in both Agent homes and ran `prepare_guest_image` against every
retained Delivery receipt with Docker rebuilds prohibited. Both homes passed.
No stand startup or pipeline execution was performed. The removed Docker tar
streams were not recreated; a durable hard-linked native-cache recovery copy was
retained under the stand state so temporary-directory cleanup cannot discard the
remaining exact filesystem artifacts.

## Protected author loading without local TCP listeners

The observations below describe the retained restricted-network runtime. Current
Delivery images install managed Codex requirements with local binding support.
Authoring guidance treats local TCP availability as policy-dependent and suggests
an offline loading mode only when a listener is denied. It still leaves final
baseline/assertion execution to the independent verifier. See
[shared public diagnostics](delivery-public-diagnostics.md) for the current checks.

The retained compiler guidance explained that even a loopback TCP listener could
fail with `EPERM` under the older default policy. In that environment the author
selected its project's offline collection/loading/compilation command,
finished after successful loading and left baseline/assertion execution to
the independent verifier. Ordinary coding tasks keep responsibility for public
regression checks. This compiler guidance applies with retained role instructions;
it does not mutate their pins or require a Flow/Configuration publication.

```sh
CARGO_TARGET_DIR=target/author-diagnostics \
  CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \
  cargo test -j 2 -p octacity-server-application --lib \
  factory::codex::tests::factory_codex_tests
```

Red: `protected_test_author_compiles_isolated_outputs_without_git_capture`
failed because the compiled public task omitted the local-listener restriction.
Green: the same task and original instruction/binding pins passed after the
compiler added the environment guidance. A coding-task assertion verifies that
the author-only prohibition on baseline assertions does not propagate to Coder.
These tests verify emitted instructions, not deterministic model behavior.

The investigation also ran an isolated native Codex invocation against the
retained source revision in the installed Delivery guest, with a two-CPU,
4-GiB, 256-process ceiling and separately retained private native logs. It
observed an ESM fixture loaded as CommonJS, an unavailable `python3` correction
command, and `listen EPERM` when Vite tried to bind loopback. After corrections,
the author loaded its tests without a listener and completed in approximately
three minutes. The unchanged emitted check then ran through the installed
isolated baseline command with preflight enabled: `completed` / `matched` in
approximately 15 seconds. No Factory Run or pipeline was started.

An additional isolated invocation with the compiler's corrected guidance returned
the prepared acknowledgement and an actual check file after approximately 110 seconds. The
installed verifier independently loaded and executed that new script, returning
`completed` / `matched` in approximately seven seconds. Generation remained
separate from assertion execution; neither invocation created a Factory Run.

A previous attempt's last completed command and later outer timeout are not
enough to identify why Codex stopped emitting events. In that attempt all observed
commands had completed; the native journal and temporary workspace were no
longer retained. Do not label the intermediate namespace error as the proven
cause of that final silence, or claim that increasing the overall timeout fixes
it. Native diagnostic files can contain protected checks and must remain private;
they are not developer rework feedback.
