# Delivery public diagnostics and local check isolation

The operator-facing behavior is documented in
[the Delivery guide](../operations/triage-and-delivery-ui.ru.md#ожидание-решения-человека-и-техническая-блокировка-ревью).
Public check failures carry the original command, observed exit code and a short,
producer-redacted explanation. Neither the projection nor the renderer needs to
recognize each individual tool error. Closed environment categories remain useful
for routing and remediation; they do not replace the concrete explanation.

The following targeted checks were run from the OctaCity repository root with
`CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`:

```sh
cargo test --locked -p octacity-server-application --lib -j 2 -- human_action_does_not_publish human_action_keeps_closed_legacy a_build_using_the_specification_schema_name delivery_public_check_contract_shares_text_bounds
cargo test --locked -p octacity-server-application --lib ticket_delivery_retains_the_review_environment_cause_until_run_details -j 2
cargo test --locked -p octacity-server-application --lib ticket_delivery_unavailable_public_check_is_blocked_before_candidate_review -j 2
cargo test --locked -p octacity-server-application --lib ticket_delivery_human -j 2
cargo test --locked -p octacity-server-application --lib ticket_delivery_protected_validation_wait_shows_retained_preparation_failure -j 2
cargo test --locked -p octacity-server-application --lib ticket_delivery_releases_accept_coder_public_check_diagnostics -j 2
cargo test --locked -p octacity-server-application --lib ticket_delivery_issue_snapshot_retains_coder_failure -j 2
cargo test --locked -p octacity-server-application --lib ticket_delivery_human_review_keeps_specification_references -j 2
cargo test --locked -p octacity-server-application --lib ticket_delivery_allows_five_implementation_attempts_before_requesting_closure -j 2
cargo test --locked -p octacity-server-application --lib ticket_delivery_ -j 2
cargo test --locked -p octacity-server-application --lib factory::codex::tests::factory_codex_tests -j 2
cargo test --locked -p octacity-server-application --lib -j 2 -- factory::authoring::factory_presets::tests::issue_delivery::
cargo test --locked -p octacity-server-application --lib -j 2 -- native_tester_completion issue_delivery_resolves_with_a_larger_project_choice_catalog ticket_delivery_retains_public_checks_from_specialized_v2_reports ticket_delivery_hides_specialized_checks_without_verified_capture
cargo test --locked -p octacity-server-application --lib -j 2 -- issue_delivery_resolves_with_a_larger_project_choice_catalog ticket_delivery_retains_preupgrade_release_pins ticket_delivery_human_review_keeps_specification_references issue_delivery_large_requirements_retain_specifications_and_choice_based_review
cargo test --locked -p octacity-server-application --lib -j 2 -- issue_delivery_resolves_and_publishes_project_contract_without_any_producer
cargo test --locked -p octacity-server-application --lib -j 2 configuration_validation_reports_the_total_document_size_and_limit
cargo test --locked -p octacity-server-application --lib -j 2 -- standalone_flow_rejects_an_oversized_resolved_document configuration_size_is_checked_after_resolving_legacy_policy_mappings
cargo test --locked -p octacity-server-application --lib -j 2 replacement_previews_measure_the_next_publication_version
cargo test --locked -p octacity-server-api-rest --test v1_handlers -j 2 publication_previews_reject_a_weak_version_precondition
cargo test --locked -p octacity-server-factory --lib -j 2 standalone_flow_limit_leaves_room_for_configuration_fields
cargo test --locked -p octacity-server-application --lib -j 2 -- ticket_delivery_unavailable_public_check_is_blocked_before_candidate_review ticket_delivery_issue_snapshot_retains_coder_failure_in_blocked_and_exhausted_runs ticket_delivery_retains_the_review_environment_cause_until_run_details
cargo test --locked -p octacity-server-application --lib -j 2 -- factory_context_catalog_covers_every_bundled_release rejected_preset_contract_identifies_the_schema_choice
cargo test --locked -p octacity-server-application --lib -j 2 -- native_tester_completion ticket_delivery_ factory::authoring::factory_presets::tests::issue_delivery:: action_projection delivery_public_check_contract_shares delivery_diagnostics_releases a_build_using_the_specification_schema_name human_action_keeps_closed_legacy human_action_does_not_publish
cargo test --locked -p octacity-server-factory --lib -j 2 -- configured_flow_tests flow_template_tests
cargo test --locked -p octacity-server-factory --lib -j 2
cargo test --locked -p octacity-server-application --lib -j 2 -- ticket_delivery_ delivery_public_check_contract_shares_text_bounds delivery_diagnostics_releases human_action_keeps_closed_legacy human_action_does_not_publish a_build_using_the_specification_schema_name factory::authoring::factory_presets::tests::issue_delivery:: preset_discovery
cargo test --locked -p octacity-server-store --lib -j 2 archived_public_checks_keep_v1_transport_bounds
cargo test --locked -p octacity-server-store --lib -j 2 released_delivery_reports_match_the_reviewed_disclosure_shapes
cargo test --locked -p octacity-server-store --lib -j 2
cargo test --locked -p octacity-server-api-rest --test v1_handlers -j 2 -- factory_presets openapi_drift
cargo test --locked -p octacity-server-api-rest --test v1_handlers -j 2
```

Red: public diagnostics disappeared from the human-action descriptor and terminal
Run summary; the implementation gate retained only a generic environment status.
Green: the real Flow retains the command and explanation through the gate, Run
details and serialized summary restoration. Unrelated private findings stay out
of the public projection. Human approval still proceeds through independent
protected validation and PR publication, including after a long human wait.

PR publication tests exercise a shallow fetch of the exact admitted base using
real Git, including a push whose acknowledgement is lost. A retained bundle
with multiple prerequisites qualifies through a fetch of the same base with
its history. Host tests exercise a stalled adapter, bounded shutdown, a
late response, and preservation of the configured timeout with a longer
claim. A legacy process that delays a write after cancellation is terminated
within the review and checks window. The GitHub adapter regression force-kills
the hosting group during Git execution and confirms that Git cannot finish its
local operation independently. Another hosted regression completes publication
with the exact candidate SHA after a helper keeps the Git pipes open. The GitHub
and VCS adapters share the bounded drain and retain their own output limits.
A successful POST or PATCH with an empty body returns a write acknowledgment
to a host that requests it. The adapter sends the acknowledgment before any
confirmation read. The POST regression returns a number and next edits the
description before confirming by that number. A stalled-body regression
confirms the PR by its marker within the original timeout. A numbered merge
remains confirmable after branch deletion or recreation, and an open PR with
a different current head remains a conflict. A temporary 404 after recreation
leaves the same numbered read eligible for retry. The host retains a correlated
acknowledgment received before or during shutdown even when the process
crashes, times out or exceeds protocol output bounds. The response boundary test delivers cancellation
as a frame completes and checks that only a full acknowledgment can survive it.
A separate timeout test retains the status-based acknowledgment when the adapter
responds during shutdown after a slow body read. The hosted publisher test
simulates the full poll interval after adapter teardown to verify the reserve
for a later pass. Legacy manifests exercise slow artifact staging and a slow
adapter response within the manual publication limit, with polling configured.
A batch regression holds another Run open while the acknowledged publication
claims its own follow-up and commits the exact PR receipt after a single POST.
The disposable PostgreSQL tests hold the Run lock during acquisition and the
configuration lock during receipt commit. An expired continuation cannot commit
its receipt, and the original acknowledgment stays available. A new process
owner replaces a read-only claim after a lost response before the attempt ends.
Cleanup of the old claim cannot release the replacement. The application test
stalls the confirmation read and checks that the batch finishes with the ACK
retained. A published-preset test confirms the PR using the same frozen review
and verifier proofs through a publication action without a Run store of its own.
When the initial write cannot fit the confirmation window, Run diagnostics
show that the publication request was withheld. The summary regression covers
both recovery and the execution failure display. The recovery test exercises
a pre-send refusal, a later accepted write, a temporarily absent PR, and one
final receipt. PostgreSQL also reads an older checkpoint with both the refusal
and an ACK and projects the wait for confirmation.
Preparation regressions hold a disk write open after cancellation. A retry of
the same operation waits without occupying a second slot, and exact staged
inputs remain reusable when another disk write cannot complete.
A protocol test rejects pre-write timeout reports for PR creation and update.
These failures still reject ordinary receipts.
Legacy hosts still receive the receipt from the original request. Run recovery
tests cover temporarily empty reads after a worker restart for both a retained
acknowledgment and an unknown write result. A regression drops the worker
after the provider write and before a recovery transition. The replacement
reads the same PR without dispatching again. PostgreSQL tests the durable
reservation, same-claim replay, and expiry while a worker waits for the Run lock.
A deferred PostgreSQL failure rolls back both the reservation release and its retry
checkpoint. A replacement claims the Run only after the committed cooldown.
The store rejects a release when a retry checkpoint lacks proof that no PR write
was sent, and retains the original reservation in that case.
An upgrade test resumes a pre-0169 publication attempt without a receipt and
verifies that its successor can only read back the publication. The hosted
regressions restore a missing interpreter, distinguish a broken pipe before
the request terminator from a crash after receiving the command, and verify
that a preparation timeout leaves time to retain the failure under the active
lease. A PostgreSQL regression allows proven legacy staging failure to settle
under a live lease after the manual step expires and still refuses new dispatch
at that deadline. The PostgreSQL tests reject a legacy worker's late commit of
a profiled retry with and without a phase reservation. They accept an unqueued
retry that commits after its predecessor's deadline and within its own window.
The unqueued cases include both a NUL and a literal Unicode escape in the Flow
input. The test verifies that the accepted Build intent retains its exact bytes
and that both Calls return their frozen metadata on separate pages of the same
Run. The full-page Call test uses the production SQL to measure the binary
result with 256 KiB Flow inputs. It also checks that the projected fields
round-trip NUL, the temporary escape marker, and literal Unicode escapes.
The 0174 plan test uses `EXPLAIN ANALYZE` to check the history read and the
receipt join with 800 attempts on one active Run and 25,000 archived Runs. It
bounds row visits and checks that the backfill retains the open attempt.
The production materializer test occupies the filesystem
worker and checks that cancellation leaves no staged inputs, even after the
worker becomes available. A second test stalls already-running disk writes,
cancels their callers, and checks both replay inhibition and the shared limit
for different publications. The numbered PR test covers a deleted head ref
for closed, merged and open PRs. A closed PR follows the configured conflict
outcome. A stalled fetch returns the closed
`fetch_base` phase during shutdown. A partial response followed by a diagnostic
frame retains the host timeout without accepting a phase from the second frame.
The server bridge regression separates the configured step budget from a longer
claim. Its adapter responds after half of the step budget has elapsed.
The workflow regressions exercise both a timed-out write and a lost response
without a timeout. The transaction that starts recovery yields its claim so a
different worker can claim the original Run before the attempt deadline.
The successor must present the current claim and the same attempt must have a
retained recovery checkpoint.
Repeated failed reads yield only the current claim and retain the
original publication diagnosis, Run version, and budget history. Failed
cancellation at expiry preserves that history too. PostgreSQL rejects a stale
release after takeover. PostgreSQL and the in-memory store skip a yielded fence
on exact batch replay, including when the Run advanced before the yield.
A replacement observer finds the original receipt after the evidence expires,
including when its first read is temporarily unavailable. Confirmation preserves
human edits to the exact PR metadata before and after the write cutoff. Tests
exercise numbered confirmation after replacing the description and reject replies
with the wrong number, repository, branch or SHA. The hosted test checks that an
older adapter still receives an ordinary v1 observation.
A read-only cooldown that crosses the cutoff returns `validation_expired`
when the next read finds no PR. The regression covers throttling both before
dispatch and during the read after an expired write was refused. Tests cover a GitHub
`Retry-After` header from a read in seconds and HTTP-date form, including a
delay of more than an hour for negotiated hosts and a malformed quota reset.
Legacy hosts receive the original bounded response. The queue skips that Run
until the timestamp. The first known timeout phase survives the cooldown and
can refine an earlier unconfirmed state. A restarted PostgreSQL store
retains the write acknowledgment and retry timestamp. The Run summary exposes
the retained step and phase while recovery is pending.
At the attempt deadline the journal retains the initial timeout and the accounting
confirmed by shutdown. Older adapters can report the host-level deadline.

The exhaustion regression supplies different errors for the first and final
candidates. The close action must show the final candidate and its exact public
check failure. The review regression also submits a blank optional explanation
and expects the original command and exit code to survive.

The waiting regression exercises the authorized detail query with a bounded
summary that omits actions. The detail view recovers the closed browser error
and frozen candidate from the action index for the same Run version. Both the
incomplete and complete index observations avoid a full journal read. Raw class
results are outside the response contract.
The Run commands test first found that an ordinary HumanGate had no fallback
when the index omitted it. Both response types can now use the exact action
query for the actions and their input schema even without Configuration or Flow
read access. The exact action link also works when the journal has not loaded
that attempt. Both bound and generic form regressions first failed because the
UI made no request for an attempt missing from the journal page. Advancing
three 15-second operator refresh intervals leaves the request count at one
for the same Run version.
Three further regressions initially failed when Retry was deep-linked to an
attempt outside the loaded journal page, when an ordinary waiting Run had only
its current node and an empty index, and when inspecting a loaded historical
attempt triggered an exact query. The exact Retry loads and submits its own
target at the current Run version. Opening an ordinary waiting Run uses the
current node for its exact query. A loaded historical attempt uses the
journal entry already on the page.
The Run commands regressions also exercise two indexed-only actions, an
off-page action whose frozen candidate differs from the Run summary, a technical
wait, and a cold link to a historical journal entry. The menu retains both
actions, the confirmation shows the selected candidate, and the last two paths
leave exact action observation idle.
Another refresh regression starts with two indexed actions that share a node
name in different Flow runs. The menu shows their coordinates and keeps the
sole remaining action selectable after the selected one leaves the index.
The frozen candidate is visible in both the bound operation and ordinary
HumanGate response confirmations. Both cases receive a newer Run version while
the dialog is open. Red: Confirm remained enabled. Green: Confirm is disabled
without sending a request. Previously submitted intents retain their existing
replay behavior. The Run page test drives the server query for a `stopped` Run
with an open confirmation. The operator polling interval obtains the newer
version and the stale dialog sends no command. A separate regression opens the
cancellation dialog before a pending refresh that returns HTTP 503. It retains
the saved Run on screen and offers retry inside the confirmation. The queue
shows the same read failure and retry controls in its confirmation. New commands
stay disabled until a successful read of the same version. The UI tests also
dispatch a click before React redraws the dialog after an authoritative query
starts or pauses. Both views block submission of the new command. A paused read
shows that it is waiting for the network. A separate Run test opens a confirmation
using an exact action absent from the summary, then delays that action read and
returns HTTP 503. It retains the material and retries the action from the dialog.
An independent artifact-page test keeps material pagination usable while Run commands are
disabled. Terminal Runs stop polling.

The v4 resolver exceeded the 16 KiB Flow data contract limit after substituting
project field choices. Removing an unused legacy Gate schema exposed a second
limit in the implementation gate with twelve short choices per field. The
gate now retains the accepted summary once alongside the reported checks and
a requirements-defect flag. At 32 short choices per field, a further resolver
regression failed on the specification acceptance gate. Delivery v4 now
constructs the accepted specification record in the input mapping and passes
it through that gate using the same schema. The 32-choice catalog resolves,
and the requirements path still publishes the specification references used
in human review. The v2 manifest uses its original gate fragment and preserves
its compiled digest.
With 40 short IDs per field the protected-validation gate input still exceeded
the old 16 KiB bound. The common encoded schema ceiling now accommodates a
valid Project catalog with 64 choices and 64-byte IDs. Existing schema bytes
and content digests are retained. The entry and depth bounds are unchanged.
The largest catalog also reproduced an oversized threshold program. The
resolver freezes the selected suffix as a bounded literal list and compares
each item using the ordinary finite gate predicate. The program still fits the
existing gate limit. The rejection regression verifies that a schema error
identifies the specific schema choice.
The editor opens retained equality rules and compact lists. Saving a full
64-choice threshold uses the same compact predicate as the server. When
opening an example fails validation, the Console displays the server's
public diagnostic path alongside the request ID.
The general Flow compilation test previously failed when adding a named alias
because the supplied example already used 64 slots. Its original 60-schema
catalog leaves room for aliases, while the versioned Delivery presets own the
expanded diagnostics.
The Issue Flow regression specializes the Issue summary and covers
`blocked` and exhausted rework with the actual command and
reason from the Coder report. The original v2 Coder schema has no diagnostic
field. The exhaustion projection initially discarded v2-format reports. The
updated schemas import the same public check shape. Reviewer and Gate share the
closed cause vocabulary and retain their own required fields. Tests pin the
original v1/v2 digests and verify public discovery pagination across the
expanded catalog. Published Runs retain their original schemas. The Coder
report can specialize the rest of the Issue summary as long as it carries
the exact admitted public-check field shape and an owner-verified candidate
capture. The retained v2 field shape omits `diagnostic`. The exhausted Run
still shows that report's exact command and exit code. A configured capture
policy on its own does not authorize publishing a report's free text. In Red,
the v2 report disappeared and the lookalike without a capture observation was
shown. Both regressions read the resulting Run details at rework exhaustion.
The v1 Rust projection and REST schema keep stable transport bounds for
archived reports. Temporarily reducing the authoring preset to 16 checks and
1024 bytes reproduced the loss of a valid archived report with 32 checks and
2048-byte text. Coder and Gate share a list shape. Reviewer uses the same text
and exit-code definitions, with a required explanation in each row. A contract
test checks the list caps against the v1 transport bounds.

The retained digests are grouped by report contract and Delivery version in
`factory_public_check_diagnostic.rs`. When publishing a changed report shape,
compile the reviewed release manifest and obtain the exact
`FlowDataSchema::reference()` from Rust. Add the new digest beside the retained
pins after reviewing the shape and producer, then extend the manifest parity
test to cover the release. Retained pins continue to protect reads of older Runs.

A private input with the name and version of the standard review schema
initially exposed its text. The action projection now requires an exact
approved schema and the matching verified Build output from the retained
ancestry. An otherwise supported legacy input without that evidence still
provides its closed reasons and action contract.

With `OCTACITY_POSTGRES_URL` set to a disposable PostgreSQL service:

```sh
cargo test --locked -p octacity-server-store-postgres --test factory_discovery unavailable_command_terminal_with_an_untrusted_schema -j 2 -- --ignored
cargo test --locked -p octacity-server-store-postgres --test factory_discovery terminal_diagnostics_require_disclosure_even_for_the_exact_public_schema -j 2 -- --ignored
cargo test --locked -p octacity-server-store-postgres --test factory_discovery configuration_canonical_byte_limit_survives -j 2 -- --ignored
cargo test --locked -p octacity-server-store-postgres --test factory_discovery configuration_with_a_large_flow_definition -j 2 -- --ignored
cargo test --locked -p octacity-server-store-postgres --test factory_discovery standalone_flow_above_the_compact_limit -j 2 -- --ignored
cargo test --locked -p octacity-server-store-postgres --test factory_discovery action_projection -j 2 -- --ignored
cargo test --locked -p octacity-server-store-postgres --test factory_discovery -j 2 -- --ignored
```

Red: after restart the store's Run summary omitted the public check detail.
Green: the single Run and list both preserve the allowlisted fields from the
terminal observation. The SQL view forwards those fields to the common Rust
projection and the private canary stays outside both summaries.
The completion test then reproduced disclosure through a terminal with a
private schema sharing the public terminal's name. Both SQL and snapshot
projections now use the exact retained contract for free text. A separate
assertion varies only the stored record's schema digest. The SQL view now drops
the observation unless its schema matches the admitted outcome.
An exact copy of the public schema also reproduced disclosure from a closed
outcome. Both the snapshot and PostgreSQL projections now consult the admitted
outcome's `public_result` flag. The regression checks closed and public outcomes
against the same compiled schema through restoration, Run details and the list.
The Coder's environment-failure outcome also opts into this disclosure.
Before that declaration both Coder regressions omitted the command and
diagnostic in the blocked Run summary. The Reviewer outcome already carries
the same declaration.

The Configuration preview regression combines individually valid schemas into
a document larger than one MiB. The validation response identifies an oversized
Configuration and carries the actual and maximum byte counts. The Console
regression uses the bounded HTTP error decoder and displays both values. The
`/` diagnostic location denotes the entire publication document. The Console
renders this diagnostic without a field navigation link.

PostgreSQL regressions cover two valid compact documents whose JSONB text
previously exceeded the storage limit. One expands the schema catalogue. The
other defines a large Flow with a small catalogue, so the separate Flow version
insert reproduced `Unavailable` even after the Configuration table was fixed.
Migrations 0135 and 0136 give `factory_configuration_versions` and
`factory_flow_definition_versions` separate 16 MiB physical JSONB limits,
consistent with `factory_flow_publications`. Both cases publish and read back
through the store. Historical rows and migration checksums are retained.
Standalone Flow preview and publication check the compact size of the resolved
Flow closure and its catalogue. A fresh publication larger than 1,046,528 bytes
is rejected. The remaining 2 KiB of the 1 MiB Configuration limit covers its
mandatory fields. The domain boundary test rejects a Flow that fills the entire
1 MiB and publishes a Configuration with a Flow exactly at the standalone limit
and maximum supported legacy policy references and settings. The store test verifies
that the rejected write leaves the same publication identity available for a
valid Flow. Exact reads and idempotent replays preserve stored versions.
At the 9-to-10 version boundary, preview and publication both measure version 10
and return the same document-size diagnostics for Flow and Configuration. An
`If-Match` for version 8 returns HTTP 412 before size validation, so the editor
offers to refresh its baseline before previewing again. PostgreSQL determines
the current version from the identity row.

Both publication checks count compact bytes without allocating a serialized
document. Configuration authoring resolves installed aliases and retained legacy
mappings before constructing and measuring the final Configuration. The boundary
test rejects 1,048,812 bytes with the old ordering and accepts the 1,048,500-byte
document with its exact Project pins. The storage adapters validate Configuration
size independently of intent matching. Source and Reporter fixtures also publish
through the domain constructor with the exact pins already in their drafts.
The store regression submits an oversized deserialized Configuration with matching
identity. It receives the actual size and limit, then publishes the original
valid Configuration with the same intent. The candidate deliverable contract
retains its own 16 KiB limit.

The action-index regression exercises a legacy worker that replaces a current
publication with the same Run version and observation time. Both a legacy item
and an empty replacement invalidate a previously nonempty page. The current
worker detects the gap and rebuilds the page at the original Run version.
Migration 0139 replaces the trigger with a check of the committed header
coordinates, item count and item formats. Migration 0138 commits the item
schema separately from the header changes in 0139. This lets publishers and
retention continue to access the two tables in their existing orders.
Supplemental diagnostics stay in a
separate nullable column so the legacy strict decoder can still read the
description. The upgrade test retains valid diagnostics, clears an oversized
value, verifies that PostgreSQL rejects oversized and non-object writes, and
checks that rebuilding the index preserves the Run snapshot.
The retention regression holds the item table in one session while
the migration waits in another. Retention can still access the header table
and commit before the migration completes. The queue regression checks that
coverage, total count and the page share one publication check per visible Run.
Completed and cancelled Runs do not need a derived action page. The terminal
Run regression first found that the in-memory worker still scheduled them.
Both stores now omit terminal Runs from backfill and return complete empty
coverage for the terminal Run version with no derived observation timestamp.
The query plan regression initially selected the broad index and filtered by
state. Migration 0132 replaces it with a partial index over visible active
Runs. In a disposable PostgreSQL fixture with 25,000 completed Runs, the
worker query switched from scanning the archive to using the partial index.
The filled-index regression runs the worker's actual SQL with 5,000 active Runs
and 40,000 already-published actions. It checks that an empty work batch does
not require comparing each Run with unrelated publications.
The supplemental diagnostics test first reproduced an overwrite of the
legacy action instructions. The typed decoder now rejects extra keys in both
the exact action page and the queue.

Migration 0129 retains the legacy `schema_identity` field in the completion
view. The base action description also remains readable by the legacy row
decoder. Server readiness checks the migration ledger. Once an upgrade applies
migrations unknown to the earlier binary, route traffic to the upgraded server.

From `ui/`:

```sh
pnpm exec vitest run src/shared/FactoryActions.test.tsx src/shared/FactoryRunSummary.test.tsx src/shared/FactoryPublicCheckDiagnostics.test.tsx src/features/factory/FactoryRunCommands.test.tsx src/shared/FactoryActionMaterials.test.tsx --maxWorkers=1
pnpm exec vitest run src/features/factory/FlowPrimitives.test.tsx src/features/factory/FactoryExampleFields.test.tsx --maxWorkers=1
pnpm exec vitest run src/features/factory/FactoryPublication.test.tsx src/features/factory/FactoryRunCommands.test.tsx src/api/client.test.ts --maxWorkers=3
pnpm exec vitest run src/features/factory/FactoryViews.test.tsx src/features/factory/FactoryPublication.test.tsx --maxWorkers=2
pnpm exec vitest run src/features/factory/FactoryViews.test.tsx src/features/factory/FactoryRunCommands.test.tsx src/shared/FactoryActions.test.tsx
pnpm exec vitest run src/features/factory/PipelineDependencies.test.tsx src/features/issues/IssueExecutionSnapshots.test.tsx --maxWorkers=1
pnpm exec playwright test tests/browser/factory-actions.spec.ts tests/browser/factory-ticket-delivery.spec.ts
pnpm exec playwright test tests/browser/visual.spec.ts -g factory-run
node --test scripts/verify-architecture.test.mjs
pnpm build
```

Red: the old Run's separately observed action omitted its explanation and source
links; the public diagnostic was missing from the card. Green: the card shows the
actual public check error without opening logs, renders markup as inert text,
keeps exact-candidate material selection and explains an old close-only contract.
Current exhaustion and validation gates follow their configured closure policy.
The exhaustion card retains the error and gives no Flow upgrade advice.
The examples screen displays the rejected schema path. The launch dialog
continues to show its field-specific blockers once. Dependency updates require
explicit profile selection when the installed Tester profiles differ in token
budget as well as time.
The decision materials regression covers accepted specification outputs whose
subject differs from the implementation candidate. The authorized artifact list
attaches exact approval record digests to visible artifacts. The action
descriptor carries ancestry without artifact identifiers or content digests.
Approval matching uses the accepted deterministic specification step and the
visible page's exact content-bound references. A Build using the same schema
name and version cannot mark an artifact approved.
The diff warning tests initially failed with a second diff for the same
candidate, an inventory error and no visible Issue. The warning now persists
until the verified capture patch opens in the authorized preview. A user with
list permission alone continues to see the warning after a failed download.
Approve, request-changes and close decisions all require an explicit rationale.
The close-only regression keeps the candidate's materials and uses a neutral
missing-diff message.
The authoring guidance also passed Red/Green: it recognizes that listener
availability depends on the selected sandbox, while retaining independent final
assertion execution.

Missing historical explanations are identified as incomplete reports rather than
inventing a cause or borrowing a different Run's result.

The public diagnostics reuse a shared stylesheet and the validation resource
formatter. Exact action readiness, paused-read messages, and versioned
previews add 1,104 JavaScript bytes. Aggregate ceilings grow by 1 KiB, and the budget
regression still rejects an additional KiB near both ceilings.

Delivery installs [managed Codex requirements](../../deployment/local-stand/factory-codex-requirements.toml)
in `/etc/codex/requirements.toml`. The requirements are part of the verified
guest image identity and apply independently of plugin and MCP settings. The
recipe creates the root-owned directory with mode `0755` before copying the
requirements with mode `0444`. Creating both via the copy can give the new
directory mode `0444`, which prevents the unprivileged Agent UID from reaching
the file. The qualification test reads the exact file as a non-root UID in
the built image. Changing the recipe gives the repaired image a new identity.
Existing Runs keep their admitted image digest.

The managed allowlist is empty and excludes domain allows from ordinary config.
Authorization continues to use `CODEX_HOME`.

```sh
PYTHONPATH=tools/tests python3 -m unittest tools.tests.test_factory_stand_triage tools.tests.test_factory_delivery_setup
OCTACITY_TEST_CODEX_IMAGE='your-qualified-delivery-image:tag' \
OCTACITY_TEST_CODEX_EXECUTABLE='/absolute/path/to/shipped-linux-codex' \
  python3 -m unittest tools.tests.test_factory_codex_network
```

The packaging regression first found that the image had no requirements file.
The native Tester upgrade regression uses a Build whose manifest and
Codex provenance contain the pre-upgrade prompt. The observer initially
rejected that Build. It now resolves the wording using the retained prompt
pin and checks all resulting protected document hashes before accepting
the output and publishing a closed protected handoff.
The native probe first reproduced `spawnSync python3 EPERM` with the old image.
With the requirements installed, the shipped Linux Codex preserves child stdout,
stderr and exit status and supports a local HTTP check. The proxy returns HTTP
403 for a domain allowed by ordinary system config. Direct TCP to a reachable
peer in the enclosing container also fails. The probe makes no model call and
the enclosing container has external networking disabled.

The stand context verifier and its fixture tests check that the preset manifests,
their parts and supplemental release assets reach the packaged build. The verifier first rejected
the new manifest because the Docker context excluded it.
The verifier reads `config/factory/presets/releases.json`. Adding a released
preset requires updating that catalog and the Rust release metadata. The Rust
parity test detects a missing manifest or supplemental asset entry. The context
preflight detects omitted files. Delivery v8 and v9 reuse the v7 manifest, and
the repository-neutral v10 reuses the v6 manifest. Versions v9 and v10 share
the gate budget asset. Preset tests compare each expanded graph with its
predecessor and verify that the change raises one-second deterministic gate
defaults to 60 seconds. Installer tests cover choosing v9 for OctaCity and v10
for other repositories, with compatible fallbacks on older Server versions.
The HTTP test follows all catalog cursors and checks that every version appears
once and that the number of results matches the reported total.

```sh
python3 tools/verify_local_stand_context.py
python3 -m unittest tools.tests.test_verify_local_stand_context
```

Rebuild the stand with this change to install the guest for new Runs. The
currently pinned Octa release supports this path. Existing Runs keep their
original image pins. Verification used a disposable container and unit tests.
