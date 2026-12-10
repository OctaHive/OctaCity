## Context

See [proposal.md](proposal.md). Completed tasks 1–11 provide Project fields, guarded selected-field writes, Issue materials, snapshot admission, ordinary UI triage/Delivery and definition lifecycle controls. Decisions 1–6 retain that baseline. Section 12 separates logical execution contracts from physical installed environments so compatible fixes no longer require pipeline republishing; its decisions and qualification are below.

Existing foundations are sufficient: typed Project catalogs, accepted results/projections, trusted Issue action/transaction/replay owners, ordinary Flow gates, CI/CD report inputs and a provider-neutral Decision Signal port. Reuse these. There are no released old publications to support; replace the affected development formats/fixtures directly. New-model history, frozen inputs and idempotent receipts still survive normal edits/restart.

## Goals / Non-Goals

**Goals:** Any agent step can fill a selected supported set of Issue fields from Project definitions, independently of pipeline/role names. Select fields once, derive one typed contract and save through the existing owner. Keep consumers configurable and safety/provenance intact. Let new Runs use compatible installed environments without pipeline edits, with exact physical dependencies frozen at admission and explicit adoption of incompatible contracts.

**Non-Goals:** Manual result-to-Issue mapping, arbitrary JSON/nested result import, multi-source field merging, casts/converters or clear-operation editing; a new workflow/policy/template engine, global semantic-role registry, write-capable agent tool, value store, provider adapter or qualification framework; unrelated cleanup, automatic merge/deployment or legacy format support. Existing Flow data/admission bindings remain unchanged in purpose.

## Decisions

### 1. Project field identity is the shared contract

Keep core priority/component/type/size and supported custom text/choice/boolean/bounded-integer/date fields. Project definitions supply stable IDs, human labels/descriptions, types, bounds, choices/order and retirement. Defaults seed choices, not Issue values. A field called risk or approved remains data; there is no global business-role registry.

A step stores a bounded selected-field set and exact definition references, with required/optional handling. The server derives one field-form schema and readable descriptors from that selection. Generated value keys represent stable field identities, not arbitrary agent aliases. The same selection determines allowed writes; operators do not define an output schema or duplicate its enums/targets. Display/step/outcome renames do not change field identity. Catalog edits require explicit reconciliation rather than silently rewriting a published form.

Use one canonical catalog/provenance/snapshot representation and update affected fixtures directly. Remove old fixed-slot/numeric-priority/fixed-three-size and omitted-default compatibility branches where superseded; retain selected choice definitions uniformly, including configured defaults.

**Alternative rejected:** A larger semantic-role enum or a mandatory mapping table. Neither is needed to fill fields whose identities and types are already known.

### 2. Agent proposes field values; the existing trusted writer applies them

Enable **Fill Issue fields** on a declared successful result of an ordinary agent step. Selection generates the structured result internally and authorizes only that selected write set. The agent receives its task, ordinary selected inputs and field descriptors and returns values in that generated form. Free text asking to fill fields grants no write capability by itself.

After normal result acceptance, automatically configure/invoke the existing trusted Issue action path for those same field identities. Reuse its record/replay mechanics; do not add a direct mutable MCP write tool, special triage executor, new scheduling loop or user-authored apply node. Any technical internal projection/action binding is generated from the field set, not a public source-path mapping API or a second operator schema.

The controller supplies the current Issue association, invocation baseline and exact form/catalog references. Capture the baseline before analysis; the model cannot choose the Issue, widen the field set or replace that baseline. Require the accepted form result for that invocation, reject unknown/unselected fields and retain actual Run/node/attempt/accepted-result provenance. A random accepted object of another schema is not imported into Issue fields.

All selected fields are required by default; existing required/optional controls can make individual fields optional. Missing optional fields preserve their values. Invalid values or missing required fields reject application atomically. No implicit defaults, casts or clearing from missing/null input; explicit clear/import/merge operations are outside this scope.

The accepted analysis result and application receipt remain distinct facts. Report fields as saved only after the guarded transaction succeeds; conflicts/pending/denied writes are visible even when analysis succeeded. Retrying a lost save acknowledgement resumes the original accepted result and operation receipt, not another model call or new Issue revision.

**Alternative rejected:** Infer fields from prose, let the model write arbitrary Issues, require manual producer/path/destination rows, or ask the operator to build a separate apply step for the standard path.

### 3. One owner validates and commits

Generalize the existing Issue mutation path, not a second writer. Reuse one domain validation implementation for writable destinations, Project types/bounds, current authority/source ownership, exact definitions, requirements/selected-field baselines and accepted provenance across stores. Commit values, field origin/applicability, history and scoped receipt atomically. Preserve unselected fields and reject conflicts without partial mutation. System identity, workflow/execution/authority state, credentials and evidence records retain their separate typed commands.

Generate immutable field/type structure at publication. At invocation/application recheck only facts that can change: authorization, field availability/compatibility, Issue baselines, required observations and accepted source identity. Callers reuse the common result; UI checks remain advisory. No repeated independent field-semantic validators in several layers; reads do not mutate or renew assessments.

**Alternative rejected:** Keep the fixed-slot writer as a legacy adapter or duplicate validation/store logic. There is one current contract.

### 4. Inputs and decisions remain composable

The agent can analyze ordinary accepted inputs before filling its form. In particular, CI/CD -> retained report -> agent analysis -> Issue fields uses existing Build/result/Artifact input paths. Configure routing for passed and failed test reports explicitly. Missing reports/infrastructure failures are distinct from a test verdict and cannot be fabricated into passing data. No new CI integration is required.

Existing Decision Signal nodes can consume declared report/context projections and select a configured route before analysis or after field completion. JEV and OpenAI remain adapters behind the existing neutral port, with their installed capabilities, rollout/fallback and evidence/authority limits. Finite-choice evaluation is not a general text/date/integer field filler. This change adds no provider adapter, live call or provider-specific write path; integration tests use the existing finite provider fixture.

Consumers select direct Issue fields, local input aliases, required/optional values, applicability/evidence and explicit materials. Existing scheduling/risk conversions and gate predicates remain configured execution mechanisms. Field filling does not add a result-to-Issue mapping facility or turn a scalar into proof. Reuse trusted observation readers/subject/criterion/environment checks for declared proof-dependent paths; protected validation/publication retain independent qualified records.

Finite-choice thresholds use the selected field and reviewed order to compile existing concrete gate rules. No shared code recognizes requirements_needed, a special size string or a triage/Delivery name. Human approval remains a separate configured gate. Freeze exact definitions, field values, materials, evidence and policy decisions once at admission; preserve per-step access and existing material bounds/owners. Later edits do not replace admitted snapshots. Explicit pipeline-to-pipeline accepted-result input remains a supported current mode.

**Alternative rejected:** Couple the fill-fields operation to CI report keys, one decision provider or a new rules framework. Existing inputs and decision steps already provide composition.

### 5. Templates and UI use the same field selector

Triage and Delivery are optional ordinary Flow configurations. Template data selects field sets, ordinary inputs, conditions/thresholds, agents and existing outcome display bindings. Extend current typed parameter metadata only as needed; shared discovery/forms/resolution do not switch on template or node names. The stand supplies the common trusted field-save capability and configured permissions without activating any business effect.

In an agent step the operator enables **Fill Issue fields** and selects Project fields once. Show labels, supported types/choices, required/optional controls and the exact save scope at publication. The generated result contract and automatic save association are technical details, not separately editable schema/mapping forms. No source-path picker, transform controls or manual apply node is required. Existing free-form result authoring remains available for other purposes without implicitly writing an Issue.

Project settings have no fixed classification roles. Reopen, step/field display renames and catalog conflicts retain selected identities and the draft. Displaying outcomes and Reporter effects remain separate opt-ins. An accepted analysis with an unsuccessful save is not shown as applied. No new presentation framework or second endpoint family is introduced. Replace superseded formats/fixtures rather than keeping legacy modes.

**Alternative rejected:** Expose the generated transport binding as mandatory user work, or retain two business-specific editors.

### 6. Proportionate qualification

At each changed public boundary run the relevant baseline and one meaningful Red/Green cycle, then directly affected regressions. Use PostgreSQL for persistence changes, schema/client checks for API changes and component/affected browser cases for UI. Do not duplicate an invariant at every layer or rerun unrelated/full workspace suites after every edit; run broader affected integration once when ready, and repeat only after a change/failure warrants it.

Use the existing harness for one unrelated CI-analysis pipeline: create supported custom scalar fields without roles, feed a retained successful/failed CI report to the agent, fill the selected fields and start an independent snapshot consumer. Rename/reopen and verify stable identities/provenance. One finite Decision Signal fixture chooses an analysis/review route without provider-specific field writes. The UI scenario configures no source/target mapping, duplicate schema or apply node; test-side APIs do not seed business definitions.

Adapt the existing ordinary-stand triage/Delivery journey for final protected test/review/publication checks without another qualification framework or repeated native PR runs per slice. Record actual results and unavailable checks honestly.

**Alternative rejected:** Prove universality only with the two templates, or add a broad verification project instead of the focused behavioral cases above.

## Risks / Trade-offs

- **Implicit save scope becomes too broad** -> Explicit opt-in and selected identities generate both the form and permitted write set; the trusted owner rechecks authority/baselines and commits atomically.
- **Generated field contract diverges from storage** -> One Project-derived contract/selection is reused for generation, accepted result and application; reject stale/incompatible forms instead of silently remapping.
- **Analysis or Decision Signal is mistaken for a trusted CI verdict** -> Keep accepted assessment, saved data and independently qualified observations distinct and reuse current proof-consuming checks.
- **Old development definitions use the replaced format** -> Update fixtures/templates and explicitly recreate/re-publish development definitions as necessary; no adapter or automatic destructive stand reset.

## Historical implementation sequence (tasks 1–11)

1. Introduce the common selected-field/form contract and reuse Issue persistence/validation.
2. Connect ordinary agent result acceptance to automatic guarded save, then current inputs/conditions/templates.
3. Publish one REST/client contract and wire the common field selector and stand capability configuration.
4. Exercise CI analysis/Decision Signal composition and the existing triage/Delivery journey, then update docs for the actual controls.

Manual result-to-Issue mapping and old-format compatibility are not deferred implementation tasks in this change. Completed tasks/reports remain historical; sections 10–11 retain completed corrections; section 12 records compatible execution-environment resolution and its [ordinary-stand qualification](verification-12.5.md).

## Admission usability and definition deletion

Admission authoring uses the existing snapshot policy. Enabling it derives queue weights from the selected Project priority order. A unique field whose stable choice IDs all match platform risk levels can be selected without recognizing business names. Other vocabularies require explicit field selection and conservatively start at Critical; ambiguity is never resolved from labels. Existing saved mappings are never rewritten on reopen. Basic controls explain their effects and show risk source/value labels; numeric weights and manual level conversions live under advanced settings. Restrictions are optional additive field/value filters, with an explicit unrestricted state when their last value is removed.

Factory Flow and Configuration deletion removes their current identities from selection and future use, retaining immutable versions and existing executions. It uses existing Project management authorization, version preconditions, scoped idempotency, audit/outbox and transaction locks. A Flow referenced by a current Configuration cannot be removed before that Configuration is removed or republished. Deletion is confirmed in the Console and is distinct from discarding an unpublished in-memory draft.

Clearing and reselecting the priority source uses the same Project-order defaults
as enabling admission. Reselecting an unchanged source preserves reviewed weights;
risk and filters remain independent.

Deletion UI is independent of executor/capability discovery and preserves unrelated
in-memory authoring/Work drafts. Fresh admission checks the entire pinned closure,
including old Configuration versions; current-version replacement never exempts
older targets from a Flow tombstone. Fresh Flow publication checks all dependency
identities as well as its root. The store locks known identities in stable order
before publication, while pinning/admission uses shared locks; replay returns
before fresh-use checks. Historical exact reads do not acquire new-use authority.
Successful deletion restores keyboard focus to the corresponding retained list
heading, using the shared confirmation fallback; cancellation retains its original
trigger as the focus target.


## Compatible execution-environment resolution

### Logical contract and physical implementation are separate

Reuse the existing installed executor/command contract as the pipeline's logical
requirement: stable identity, supported compatibility major, inputs/results,
evidence semantics, required capabilities and authorized bounds. Preserve the
operator's exact Role/Profile settings, instructions, model choices, skills,
source/capture selections and business policies. An implementation image, native
compiler task digest or physical worker Build binding must not by itself force
another Profile/Flow/Configuration publication. This concerns installed Factory
environments; it does not make arbitrary user-authored CI Build versions,
repository revisions, selected documents or Issue definitions float.

The trusted installation owner selects its current compatible implementation
using existing contract/readiness validation. A physical executable digest may
change within the same already authorized logical capability. Adding a CA package,
repairing installed tools or rebuilding an image without changing the contract
requires no pipeline editing. Compatibility requires matching declared contracts
and the selected source/toolchain prerequisites, not a comparison of image tags,
profile names or hash suffixes. Reuse existing checks once at their owner; do not
build a semantic-version inference engine, dependency graph or general resolver.
A minor/patch label cannot excuse an incompatible schema or wider logical access.

A step's capture paths may narrow the installed compiler's supported paths,
including descendants of an installed root. Admission preserves that exact
selection rather than requiring equality with the entire installation ceiling.
The native capture instruction is narrowed to those frozen paths for signing
and retained output verification; its other limits, exclusions and verifier
identity stay installed and exact. Missing capture support or a path outside
that ceiling blocks execution, including component-prefix lookalikes.

The original Profile publication remains intact when its executable/Build
coordinates differ from a newly admitted compatible implementation. Retain the
logical qualification with the existing Build intent and Role package, and
verify both against the same admitted operation. Project only already authorized
executable grants and unchanged command arguments onto the resolved physical
reference; retain models, plugin protocols, explicit independent verifiers and
all other authority exactly. An implicit native primary result follows the
admitted executor. Reuse the existing complete candidate qualification for new
admission, including verifier/evidence availability and step-bound requests;
static compiler declarations do not require an artificial profile candidate.

A different contract major, an incompatible input/output/protocol/evidence
contract, or increased logical permissions/resources beyond the reviewed bounds
requires explicit operator adoption. Do not silently change models, instructions,
required tests, publication targets, source write paths, secrets or network access.

The existing file installer declares the current native Build/tool/model for each
logical identity and explicit major. It reuses the current input/parameter schema
and derives outputs and permission bounds from the native compiler, normalizing
only its own executable revision. Validate these declarations offline before
startup; retained native implementations stay available without becoming
competing authoring defaults. Public profile and command discovery carries the
logical reference separately from physical hints. Stand worker/image updates do
not republish seeded agents, and shared model/command identities exclude physical
Build coordinates even after an earlier incompatible contract change. Verification
command identities remain stable per mode and suite when timeout/policy changes;
these settings change the policy fingerprint and current declaration, not the
upgrade relation. Retain previous native programs independently. Binding
discovery uses the exact native compiler selected by the current capability,
including executable-only updates on the same Build with old compilers retained.
The installer carries exact retained implementation selections independently
of current declarations, so removing an unavailable current declaration cannot
restore a superseded authoring choice. The existing catalog excludes those selections from new
authoring discovery while preserving them for admitted Runs. Authorized catalog
projection retains these exclusions. Do not infer retirement from shared physical
tool/model identities or hash suffixes; unrelated exact Builds stay selectable.
Reuse one complete native selection: Build, tool, plugin, model and the compiled
task for static commands. Resolve file selectors uniquely through native compiler
facts rather than reproducing task hashing in Python. Apply history-only
exclusions to technical AI capability discovery and both manual/example binding
construction. An incompatible current implementation must not silently restore
a historical exact binding without a logical contract; retained Profile reads and
admitted Run dispatch remain available.

### Resolve once at Run admission

At the existing durable Work/Run admission boundary, resolve the installed
implementations for the reachable execution closure, including eligible profile
candidates and nested/conditional steps. Retain exact contract and implementation
references, image/content identities and existing executable/task/Build bindings
in the existing Run admission snapshot before dispatch. Per-attempt Task
Envelopes and ordinary Builds are still materialized later from that resolution
and the declared inputs/accepted results; admission does not invent future
candidate revisions, precompute all invocation payloads or execute every branch.
Reuse the current admission transaction, receipts, snapshot and execution-package
owners; introduce no second snapshot store.
Manual/Source admission and the shared text/Issue intake call the same resolver
against one owned installation view before retaining the Run. Wire the catalog
into the actual Issue execution publisher as well as direct text intake; a
document-only reader does not need that execution dependency. Lost-ack replay
returns the retained admission before consulting a replacement installation.
The same published Configuration can admit Run A against installation A and,
after a compatible update, Run B against installation B without changing either
published definition.

Dispatch, child execution, node retry, restart and lost-ack replay consume the
retained resolution rather than rediscovering the current installation. A later
profile selection chooses among the candidates resolved for this Run. An update
while a Run is queued or awaiting a human gate cannot change its later steps.
Resolve against one consistent installation view; concurrent update/admission
must retain one coherent package, never mixed bindings or duplicate Work/Runs.
If no compatible implementation exists at admission, return the existing bounded
readiness blocker. If a retained implementation is later unavailable, explain
that fact without substituting a newer image. Native compiler prerequisites
(Task Context and scoped validation) remain mandatory for each resolved binding.
Retain missing-implementation waits on the existing lifecycle checkpoint, under
the current attempt/fence, and expose their safe cause and exact attempt in Run
details. Preserve attempts, pins and budget reservations until authoritative
progress. Carry current wait metadata through the common checkpoint-advancement
operation when accepting control intents; controls do not establish recovery.
Manual-choice discovery must reuse runtime's retained-candidate qualification:
a current catalog change or outage cannot hide qualified candidates already
frozen in a Run. Discovery needs the optional current catalog only for ordinary
exact candidates. Preserve common deadline, cancellation, pending-control, cycle
and commitment checks; offering a retained candidate grants no execution access
and cannot introduce a newer profile or implementation.
Exact production executor and command-policy dispatchers must preserve this
bounded missing-implementation classification before calling native adapters,
including observation and cancellation; ordinary unqualified selections keep
their existing error class. Project phase-pool requirements for the chosen
execution slot from its admitted physical pin in both entry publication and
authoritative reconstruction. Preserve unrelated exact capabilities and published
pool settings; use the retained profile choice or preceding retry intent rather
than the current installation. Thus new B Runs can enter their configured pool
while old A Runs retain their original requirement.
A first missing-implementation failure during cancellation must be checkpointed
under the current fence after the external call and reach Run details. Restoring
the implementation clears that current wait without declaring the operation
stopped; only verified stop receipts account usage and permit terminal cancellation.
Static Codex and command materialization must preserve the same bounded cause
before publishing private inputs. Share exact-command lookup across dispatch and
retained observation, and share immutable-context error classification across
Codex and commands: confirmed missing versions of qualified intents are blockers,
while storage/policy outages retain their transient class.
The same bounded failure must also survive retained-output observation of an
already accepted Build when its exact implementation is absent. Recover the
original Role package and implementation instead of trying the current installed
replacement. A transient storage outage is not evidence that an implementation was
removed. Existing policy enforcement and
credential availability checks still apply; freezing a package grants no access.

### Explicit update is a contract transition

Use the ordinary Flow draft and existing capability discovery/publication controls
for **Update pipeline dependencies**. Preview the old/new logical contracts and
any resulting schema, permission, resource and binding changes, with physical
image details available only as secondary inspection. Apply confirmed changes
atomically to the current draft; preserve routes, selected Issue inputs and
unrelated settings. Cancellation, stale review and ambiguous/unavailable targets
must preserve the draft and explain the blocker. Publish through the normal
versioned Flow/Configuration path; preview/application starts no Run or provider
effect. Compatible environment rebuilds require neither this action nor a banner
claiming that the pipeline is stale.

The Console uses current profile/command discovery plus the existing execution
binding resolver for this review. It groups declared identities, supports an
explicit target when several exist, and can select an already published profile
of the same Role version when old settings do not qualify. It never synthesizes
profile publications. Re-read relevant discovery and resolve profiles before
applying; compare the prepared draft as well as its baseline so installation
changes and delayed replies cannot overwrite a newer edit. Keep arbitrary CI
Builds and published subflow references exact. Existing overlays own keyboard
focus; inherited-disabled controls and closed details are excluded from tab stops.

Reuse the existing REST authoring/readiness and Run diagnostics contracts for
safe logical requirements and resolved implementation identities. No new endpoint
family, per-node image chooser, universal `replaces` relationship graph, background
republisher, legacy reader or special triage/Delivery execution mode is needed.
Update development fixtures directly. Preservation of accepted Run history is
execution correctness, not a requirement to support abandoned development formats.

### Focused qualification

Use one ordinary published pipeline for the decisive regression: Run A freezes
installation A; install a compatible CA/tooling fix; Run B from the unchanged
Flow and Configuration freezes B. Retry/resume A, including a deferred nested
step, and prove it still uses A. Exercise restart/lost acknowledgement and the
concurrent admission/update case through the existing store contracts. At the
same public boundary, an incompatible major/schema/permission update must block
new admission until an explicit reviewed publication, with no automatic widening
or latest-image fallback. Use the existing Console journey to cover preview,
confirmation/cancellation and stale drafts; add no separate qualification system.
The Delivery guest must also run the unchanged packaged Octa executable through
its actual dynamic loader. Qualify a content-pinned official Node/Trixie base
with the existing Linux image tests; do not patch the released runner or infer
ABI compatibility from an image name alone.
