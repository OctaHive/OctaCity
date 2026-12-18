# Factory Work Collaboration Specification

## Purpose

Defines persistent provider-neutral tasks with configurable Project business workflows, explicit guarded status actions, editable revisions, exact Factory execution history, separate external synchronization and operator discussion without replacing execution authority.

## Requirements

### Requirement: Internal Issues exist independently of execution and providers
The server SHALL provide a Project-owned Issue with a stable internal identity, unique Project-local display key, bounded title and description, optional acceptance input, configured business metadata, and immutable content revisions. Authorized operators SHALL be able to create and edit manual Issues without an external connection, repository, model, or Factory Configuration. Editing SHALL require the observed Issue version and scoped replay; exact replay SHALL return the original outcome and changed reuse SHALL conflict. Saving an Issue SHALL NOT start execution or require invented acceptance criteria. Status/workflow changes SHALL use their explicit guarded commands rather than generic metadata editing. Task business metadata SHALL NOT constitute a Factory Decision or execution permission.

#### Scenario: Operator creates a manual draft without integrations
- **WHEN** an authorized operator supplies valid task text in a Project without a provider or Factory Configuration
- **THEN** one Issue is created with a stable key and initial revision, no Work or Run is admitted, and incomplete execution prerequisites remain explicit

#### Scenario: Two operators edit the same revision
- **WHEN** both submit different edits against the same observed Issue version
- **THEN** at most one new revision commits and the other receives a conflict without overwriting content or creating execution

### Requirement: Project business workflows are configurable and versioned
Each Issue-enabled Project SHALL provide a bounded immutable workflow version with stable status/transition identities, editable names/order, one required workflow-level `initial_status_id`, a bounded unique workflow-level `terminal_status_ids` set and explicit permitted from/to transitions with authorized origins and supported evidence requirements. Status entries SHALL contain ID/name only, without `initial` or `terminal` flags. Workflow initial/terminal references SHALL belong to that same definition; the terminal set SHALL be allowed to be empty. Validation SHALL reject invalid references, duplicate terminal selections, missing initial selection, unsupported guards, legacy status flags and exceeded bounds. A declarative editable default SHALL permit first manual creation without workflow administration, Factory or provider setup. New Issues SHALL use the selected default's initial status. Replacement SHALL preserve referenced versions and affect new Issues without silently repinning existing Issues, mappings or actions. Existing Issue workflow adoption SHALL require a separately authorized reviewed version/status correspondence, compatible source mapping and current field ownership, invalidate old automated applicability, and change no frozen Work or provider state. Status names and workflow terminal selections SHALL have no built-in execution/acceptance semantics.

#### Scenario: First manual task uses the Project default
- **WHEN** a permitted creator saves a task before configuring a provider, Factory or custom workflow
- **THEN** the Issue pins a valid default workflow and its initial status without requiring the creator to publish policy or start execution

#### Scenario: Operator renames statuses and publishes replacement rules
- **WHEN** an authorized administrator publishes a valid replacement workflow with custom names or transitions
- **THEN** new tasks can select the new default while existing tasks/actions/history retain their exact version and stable status identities until reviewed adoption

#### Scenario: Workflow chooses initial and terminal statuses independently of order
- **WHEN** an administrator reorders or renames statuses and selects one initial status and zero or more terminal statuses in workflow settings
- **THEN** the retained workflow references those stable IDs without duplicating flags in status entries or introducing provider or execution prerequisites

#### Scenario: Workflow settings reference absent or duplicate statuses
- **WHEN** an initial or terminal reference is absent from the workflow, the initial selection is missing, terminal IDs repeat or legacy status flags are submitted
- **THEN** validation rejects the definition without partial publication, default change or provider effects

#### Scenario: Replacement references invalid or unsupported transitions
- **WHEN** its initial state, edge endpoints, bounds or evidence requirements are invalid
- **THEN** publication fails without changing the Project default or existing Issue behavior

### Requirement: All business status moves share one guarded transition boundary
Manual commands, accepted pipeline actions and permitted source observations SHALL use the same Issue business-transition boundary. It SHALL verify current visibility/rights, exact Issue/workflow/status preconditions, allowed direct edge/origin, field ownership and configured exact evidence before publication. Status revision/history, scoped replay, safe audit and any authorized retained outbound intent SHALL commit atomically or recover as one original operation. History SHALL identify before/after statuses, workflow version, safe reason and actor or exact execution/action/observation. Exact replay after later changes SHALL return its original receipt, and changed reuse SHALL conflict. Forbidden moves SHALL NOT infer a multi-edge path, partially change metadata, emit provider intent or resolve an execution gate. Status movement alone SHALL NOT start/retry/cancel execution or grant delivery/acceptance; progress reads SHALL NOT create status revisions.

#### Scenario: Manual move follows an allowed edge
- **WHEN** an authorized operator submits the current Issue/status version and a permitted transition
- **THEN** one organizational status/history receipt commits without a Work/Run or provider prerequisite

#### Scenario: Move is forbidden or source-owned
- **WHEN** a manual or pipeline command lacks its edge, current authority, ownership or required exact evidence
- **THEN** it returns a safe denied/conflict/validation result without partial history, provider effects or execution-state mutation

#### Scenario: A terminal-looking status is selected
- **WHEN** an allowed organizational move reaches a status named Done or selected as terminal in the workflow
- **THEN** existing verification, Decision, human-gate and delivery requirements remain independently authoritative

#### Scenario: Lost transition response is retried after another move
- **WHEN** the original command is replayed after the card has advanced
- **THEN** its original receipt returns without moving the card backward or appending another transition

### Requirement: Pipelines change Issue status only through explicit accepted actions
Existing trusted-action contracts SHALL support an installed provider-neutral Issue-status action on a selected declared outcome, with exact workflow/transition, authorized Issue association, requirements binding and accepted Work/Run/Flow/cycle/node/action provenance. Configured supported evidence SHALL remain authoritative. No special node kind, external source or paid model SHALL be required. Completion, stage/status names, raw model prose and unhandled errors SHALL NOT infer status movement. Execution association SHALL retain guarded status applicability; successful sequential commands from that same retained action lineage SHALL remain possible without treating their own status-only changes as new requirements. Committed manual/source status moves, status moves from another execution, workflow adoption or requirements changes SHALL invalidate older applicability even when the visible status or requirements text returns to the same value. Starting another execution, unchanged source reads or unrelated metadata edits SHALL NOT alone invalidate applicability. Stale/conflicting actions SHALL preserve accepted history and report their exact condition without silently retargeting, overwriting newer intent or starting another execution. Original command replay/recovery SHALL produce at most one status receipt. Missing Issue association SHALL NOT cause guessed association or task creation; legacy unlinked execution remains supported.

#### Scenario: Triage completes with an explicit eligible outcome action
- **WHEN** an accepted configured outcome selects Triage-to-Ready for its applicable Issue revision/workflow
- **THEN** that organizational move commits with its exact action provenance rather than treating completion as Done

#### Scenario: Pipeline has no Issue-status action
- **WHEN** its Run or intermediate stage completes
- **THEN** card business status remains unchanged and only execution progress changes

#### Scenario: One execution performs successive configured moves
- **WHEN** its accepted entry and later outcome actions follow allowed edges with unchanged requirements and no intervening competing intent
- **THEN** both retained commands can advance status once each through the shared transition boundary

#### Scenario: Old execution finishes after requirements or status changed
- **WHEN** a new revision, another execution, manual move or external transition invalidated its applicability, including a move away and back
- **THEN** its status command conflicts without overwriting the newer card or discarding its historical execution result

### Requirement: One Issue retains multiple exact executions
An Issue SHALL retain zero or many explicit execution requests and associated immutable Work Envelopes in its owning Project. Each Work SHALL remain associated with at most one Issue and exactly its existing Factory Run; legacy unassociated Work SHALL remain valid. Each execution SHALL identify its exact requirements revision or legacy input provenance, configuration, repository/base, mapping, and existing Run history. A node retry or requirements cycle SHALL remain within its original execution, while a later intentional processing request SHALL use a distinct admission identity. Multiple active executions SHALL be represented individually rather than collapsed into one agent or outcome.

#### Scenario: Assessment and implementation use different pipelines
- **WHEN** independently authorized inputs admit the same linked external task to assessment and implementation
- **THEN** one Issue lists both Work/Run associations without changing either input's deduplication identity or introducing a second Run for a Work

#### Scenario: An earlier node is retried
- **WHEN** an eligible infrastructure retry is accepted through existing controls
- **THEN** the Issue shows that retry in its original Run history and creates neither another Issue nor another execution request

### Requirement: Starting execution freezes a reviewed Issue revision
An authorized execution request SHALL bind the reviewed Issue version and content digests to an exact visible Factory target, repository/base policy and versioned task/acceptance mapping. For an Issue-snapshot target it SHALL also freeze selected built-in/Project property values, effective classification, exact Project definitions, classification applicability/provenance, selected comment/document bytes and source identities/digests, and authorized evidence references. No producing Flow, terminal, outcome or triage Run selection SHALL be required. The Issue revision, selected fields and material references SHALL be checked again at final admission so asynchronous input preparation cannot admit a substituted or stale snapshot. Selected bodies SHALL use independent current authorization and retention checks; their combined UTF-8 content SHALL be at most 1 MiB and within any stricter published consumer bound. It SHALL validate ordinary admission authority and required inputs, publish immutable Project-owned inputs through the shared recoverable intake boundary, and admit Work through existing scoped replay. Publication, admission and Issue association SHALL recover to the same logical request after restart or lost acknowledgement. A request SHALL NOT be reported admitted before its exact Work/Run association is durable. A later Issue edit, comment append or document publication SHALL NOT alter queued or running Work, Context, profile, priority or retries.

#### Scenario: Requirements change during execution
- **WHEN** an operator edits an Issue after its first execution is admitted
- **THEN** the Issue exposes the new revision while the first execution retains its original input and is labeled as using that earlier revision

#### Scenario: Admission committed before association acknowledgement
- **WHEN** a request is retried after its admission committed but its association or response was interrupted
- **THEN** recovery attaches and returns the original Work/Run without another publication identity, base resolution or admission

#### Scenario: Acceptance input or reviewed version is invalid
- **WHEN** the selected pipeline requires missing acceptance input or the reviewed Issue version is stale
- **THEN** the request is rejected with an actionable validation/conflict result and no silently updated or fabricated execution input

#### Scenario: Classification changes during input preparation
- **WHEN** the reviewed classification or requirements changes before a new Issue-snapshot execution commits admission
- **THEN** admission reports a conflict or failed prerequisite without silently taking newer values or publishing a Run for a mixture of revisions

#### Scenario: Execution resumes after a later Issue edit
- **WHEN** an admitted Issue-snapshot request is replayed after the Issue has changed
- **THEN** it returns the original Work and snapshot without re-reading current values as replacement inputs

#### Scenario: Selected material changes while admission is pending
- **WHEN** a reviewed Issue material selection is replaced before admission commits
- **THEN** admission requires fresh review and publishes no Run with a mixture of old fields and newly selected text

#### Scenario: New discussion arrives after review
- **WHEN** an unselected comment is appended after snapshot review or admission
- **THEN** it is absent from the selected snapshot and neither substitutes input nor creates another execution

#### Scenario: Selected text is unavailable or exceeds its aggregate limit
- **WHEN** required comment/document content is inaccessible, expired, digest-incompatible or above the declared count/byte bounds
- **THEN** preparation reports a bounded material-specific blocker without guessing another source or fabricating empty text

### Requirement: Native source association is stable and scoped
An Issue SHALL have zero or one primary external source link in the initial release. Links SHALL use trusted provider installation, native resource and native item identities within the owning Project and accepted security partition, independently of display URLs, names, numbers, credentials and pipeline input identities. Concurrent imports SHALL resolve one Issue for that key. Explicit attachment of an existing native task to a manual Issue SHALL require current visibility, authorized source access and ownership review; an existing association to another Issue SHALL conflict without automatic merge or hidden-target disclosure. Provider-specific wire objects SHALL remain outside the Issue domain contract.

#### Scenario: Two inputs discover one native issue concurrently
- **WHEN** two authorized inputs in one Project observe the same stable native task
- **THEN** they resolve one internal Issue while retaining independent admission and observation provenance

#### Scenario: Connection name or credential changes
- **WHEN** an authorized connection is renamed, rotated or adopted without changing its native installation/resource/item identity
- **THEN** the existing link remains attached and no duplicate Issue or Work is created

#### Scenario: Manual Issue is attached to an already linked source
- **WHEN** an operator tries to attach a native task already associated with another visible Issue in the Project
- **THEN** the command reports a safe conflict and the canonical visible association without merging histories

### Requirement: Source import and refresh do not imply execution
Installed authorized Source capabilities SHALL be able to create and refresh internal Issues without a configured pipeline target. Synchronization SHALL refresh retained linked tasks independently of their current match against execution-input selectors. Import/refresh SHALL validate native identity, observation provenance, content bounds and ordered or reconciled freshness; repeated unchanged observations SHALL create no new content revision, and stale or uncertain observations SHALL NOT overwrite a newer accepted revision. Source text and native labels/state SHALL remain data rather than lifecycle commands. Existing enabled execution inputs SHALL retain their separate configured admission semantics.

#### Scenario: Linked issue no longer matches the intake selector
- **WHEN** its labels change so that it no longer matches its original execution input while authorized link refresh remains enabled
- **THEN** its internal card can refresh without a new execution or removal of retained history

#### Scenario: An older observation arrives late
- **WHEN** a source returns an observation older than the accepted version or cannot establish its freshness
- **THEN** the system retains current content and classifies or reconciles the observation instead of applying arrival-order overwrite

#### Scenario: External text changes while a Run is active
- **WHEN** a fresh authorized observation changes source-owned requirements
- **THEN** a new Issue revision is retained while the active execution snapshot stays unchanged and no edit-triggered Run is created

### Requirement: Synchronization uses explicit capability-supported field ownership
Every source link SHALL retain an exact versioned mapping and explicit pull/push settings. A managed field SHALL have one declared authority and direction: source-owned pull, OctaCity-owned push, or unsynchronized. The mapping SHALL validate supported fields, finite values, managed native effects, scope and independent read/write grants before activation. Source-owned fields SHALL reject local replacement while linked; local-only fields SHALL remain editable. Unsupported provider operations SHALL be reported unavailable rather than silently ignored or advertised as full bidirectional synchronization. GitHub, GitLab, Jira and other provider names SHALL have no intrinsic task lifecycle meaning, and absent adapters SHALL not block manual Issues.

#### Scenario: Operator selects an unsupported remote field write
- **WHEN** a mapping requests a field or direction the installed Reporter does not support
- **THEN** validation rejects that mapping without starting synchronization or inventing a provider operation

#### Scenario: Operator edits source-owned description locally
- **WHEN** a linked Issue's mapping declares its description source-owned
- **THEN** local replacement is rejected with the ownership reason while unrelated local metadata remains editable

#### Scenario: Deployment has no native GitLab or Jira adapter
- **WHEN** it uses manual Issues or another installed provider
- **THEN** those tasks and executions remain usable without claiming that the absent adapter is available

### Requirement: External status mappings translate fields without defining the workflow
Source status mappings SHALL be separately versioned from Project workflows and pipeline action selection, reference stable internal statuses and compatible workflow versions, and advertise only installed readable/writable native values/effects. Each managed status field SHALL have one authority/direction: source-owned pull, OctaCity-owned push or unsynchronized. A fresh authorized pull SHALL resolve exactly one configured target and use the shared permitted-transition boundary; absent/ambiguous mappings, forbidden edges, stale applicability or missing evidence SHALL remain explicit conditions without guessed targets or intermediate moves. Source-owned status SHALL reject manual/pipeline replacement; native divergence for OctaCity-owned status SHALL NOT become an incoming transition. Unrelated fields SHALL remain preserved. Native state/labels SHALL have no intrinsic meaning, and provider/connection selection SHALL NOT define or replace the Project workflow. A pull echo SHALL create no new transition, revision, action or execution. Overlapping native writes from a card-status push and direct Factory source effects for the same outcome SHALL require one explicitly reviewed producer or rejection, not duplicate projection paths.

#### Scenario: Same internal status uses different provider vocabulary
- **WHEN** supported mappings translate Ready to GitHub label effects or a fake provider's opaque native value
- **THEN** the Project workflow and pipeline action remain identical, while unsupported real adapters/operations are not offered

#### Scenario: External closed value has no configured transition
- **WHEN** a source observation is unmapped, matches several targets or would require a forbidden direct edge
- **THEN** synchronization exposes that condition and preserves the current card status instead of assuming Done or executing hidden intermediate transitions

#### Scenario: OctaCity owns the status and the provider is unavailable
- **WHEN** an applicable accepted status action commits while its exact mapped push cannot complete
- **THEN** local status and history remain retained, synchronization reports pending/exhausted separately and no Run result is rewritten

#### Scenario: Two configured producers target the same native field
- **WHEN** an outcome enables both a card-status push and overlapping direct source-update effects without an explicit single producer
- **THEN** validation rejects the overlap before duplicate outbound intent is accepted

### Requirement: Accepted updates use durable reporting without changing execution authority
Outbound synchronization SHALL originate only from a separately authorized Issue metadata command or an accepted configured Factory action. It SHALL retain exact Issue/source/mapping and originating command or Work/Run/action provenance, preserve unmanaged external fields, and use existing durable Reporter ordering, fencing, unknown-response observation and bounded reconciliation. Observing a pull echo or replaying a receipt SHALL NOT create a new logical action or execution. Unreconcilable concurrent changes SHALL become explicit conflicts; resolution SHALL require a reviewed preconditioned desired state or policy change within current grants. No comment, raw model answer or native label SHALL directly select an execution transition, claim acceptance or widen authority.

#### Scenario: Triage completes before the provider recovers
- **WHEN** its accepted configured action records a business result while the external system is unavailable
- **THEN** the result remains retained, reporting is pending or exhausted under its bounds, and the Issue does not mark the successful execution failed

#### Scenario: Remote write acknowledgement is lost
- **WHEN** the Reporter may have applied a managed update but its response is lost
- **THEN** recovery observes and reconciles the same desired effects without another logical action or Run

#### Scenario: Source association or mapping changes after execution intent
- **WHEN** a source is attached after an unlinked execution started or a reporting mapping is replaced while an operation is pending
- **THEN** the card does not retroactively authorize that execution to report to the new link, and committed operations retain their original native target/effects subject to current grant checks

#### Scenario: Remote managed field diverges concurrently
- **WHEN** an observed remote edit cannot safely converge under the retained authorized mapping and ordering policy
- **THEN** the link reports a conflict and requires a new reviewed resolution rather than silently broadening or replaying an obsolete write

### Requirement: Task, execution and synchronization states remain independent
Issue reads SHALL separately expose configured business metadata, every current execution's technical and verification state, and link synchronization health/freshness. Current AI profile/model and enrolled worker identity SHALL be shown only when available and independently visible; queued, parallel and historical work SHALL remain explicit. Provider throttling, inaccessible/deleted remote tasks, disabled connections and revoked grants SHALL preserve local task/history and perform no unauthorized provider fallback. No latest-completed-Run shortcut SHALL establish overall task acceptance.

#### Scenario: Two executions are active and one awaits a worker
- **WHEN** an Issue has parallel authorized processing and only one execution owns an assigned Job
- **THEN** its card identifies each execution and its actual available executor/profile facts without inventing a single active assignee

#### Scenario: Provider access is revoked
- **WHEN** the next synchronization operation would require a revoked read or write grant
- **THEN** no corresponding provider call occurs, the link reports blocked synchronization, and local task reads/edits and unrelated manual execution remain usable

### Requirement: Execution history and checks remain evidence-bound
The card SHALL expose bounded execution and result views identifying exact Issue revision/request, Work, Run, Flow Run, cycle, Node Attempt, Build/Attempt/Job, candidate, evidence, assessment and Decision references as applicable. It SHALL distinguish technical completion, verification pass/failure, pending or missing branches, indeterminate evidence, superseded candidates and accepted/rejected Decisions. Model summaries, task metadata, comments, stale results and one successful Build SHALL NOT establish acceptance. Authorized log access SHALL reuse existing Build/log contracts and SHALL NOT expose raw provider transcripts or hidden reasoning through the task timeline.

#### Scenario: Old execution passed a check
- **WHEN** another execution or candidate requires new verification
- **THEN** the old pass remains historical with its exact subject and cannot satisfy the newer gate

#### Scenario: Required evidence is missing or indeterminate
- **WHEN** a required report is absent, expired, failed or indeterminate
- **THEN** the card reports that condition and cannot label the required check successful

### Requirement: Discussion is bounded append-only operator data
Authorized management clients SHALL be able to append plain-text comments and one-level same-Issue root replies with stable identity, monotonic Issue-local sequence, server timestamp, actual management-actor provenance and content digest. Limits SHALL be at most 16,384 UTF-8 bytes per nonblank body and 1,000 lifetime comments per Issue or stricter deployment bounds. Scoped replay, sequence allocation, safe audit and publication SHALL commit atomically. Exact replay SHALL not append another comment; changed reuse SHALL conflict. Recognized credentials/private-capability patterns SHALL be rejected before publication. Generic operational/card/queue payloads SHALL contain metadata only, and no external comment synchronization or attachments SHALL be implied.

#### Scenario: Operators comment concurrently
- **WHEN** two permitted clients append different comments
- **THEN** both can receive distinct ordered identities without changing an execution version/budget or overwriting another body

#### Scenario: Reply targets another Issue or nested reply
- **WHEN** its parent is not a retained root comment in the same visible Issue
- **THEN** the command rejects before publication without revealing a hidden parent

#### Scenario: Lost comment response is replayed
- **WHEN** the exact authorized append is retried after restart
- **THEN** the original logical comment result returns without another sequence allocation or audit mutation

### Requirement: Comments cannot become Factory authority
Reading or appending discussion SHALL NOT invoke a model, start/retry execution, reserve WIP, grant approval, choose a transition or update an admitted Context. Discussion SHALL remain outside execution inputs by default. A separate authorized execution request or explicitly configured automatic input SHALL be able to include bounded, explicitly selected same-Issue comment text in a new immutable Issue snapshot, retaining exact source identity/digest and independent body authorization. No discussion thread SHALL automatically enter a later model's Context; an unselected appended comment SHALL NOT change a reviewed material selection.

Selected comment text SHALL be task-context/reference data under the declared input mapping and SHALL NOT establish evidence, approval, controlling-policy authority or a human-gate response. Clarification for a waiting gate SHALL still require an independently confirmed schema-valid response to that exact declared gate, consumed through the existing owner contract. Changes to authoritative requirements SHALL still use the reviewed Issue content/edit contract.

#### Scenario: Comment mentions an agent or asks for approval
- **WHEN** its text asks an agent to retry, approve or deploy
- **THEN** it remains operator discussion and creates no execution/control intent

#### Scenario: Operator answers a waiting clarification
- **WHEN** the operator separately confirms the exact current gate's declared response
- **THEN** the ordinary control command records immutable intent and the Flow owner later consumes it without importing the whole discussion

#### Scenario: Operator explicitly selects a comment for a new execution
- **WHEN** an authorized reviewed snapshot request selects a permitted retained same-Issue comment
- **THEN** its exact text/digest is frozen as declared task-context data without importing other comments, granting approval or changing an existing Run

### Requirement: Decision queue items derive only from current eligible Factory intent
The server SHALL expose shared visible Project/global queues and Issue-scoped actions across associated executions. Each item SHALL retain exact Work/Run/Flow/cycle/attempt/contract and candidate bindings, allowed responses, actionable time, deadline and observed Run version, plus Issue identity when linked. Eligibility SHALL derive from current authoritative human gates, bound operation requests and permitted infrastructure retries, never names, comments or Issue status. Reads SHALL reserve no authority; resolution SHALL use existing idempotent preconditioned controls, not an Issue-state or queue-close setter.

#### Scenario: Two Runs need different human responses
- **WHEN** two executions under one Issue each expose a declared current gate
- **THEN** the queue shows separate exact targets and cannot apply one answer to the other

#### Scenario: Generic response attempts a bound operation
- **WHEN** a client tries to bypass a delivery/promotion/escalation contract through a generic response
- **THEN** the existing control boundary rejects the intent without a queue-specific bypass

### Requirement: Queue freshness and command outcomes remain distinct
Action queries SHALL identify observation/coverage, filter expiry/cancellation/supersession and current source versions, and distinguish waiting, recorded intent pending owner, consumed and historical results. Delayed projections SHALL not present stale actions or authoritative empty coverage. Mutation eligibility SHALL be revalidated independently. Competing fresh responses SHALL admit at most one intent and winning exact replay SHALL survive later progress. Issue edits SHALL NOT substitute for a Run precondition or retarget a pending action.

#### Scenario: Response is recorded before owner completion
- **WHEN** a guarded response commits while owner consumption is pending
- **THEN** it is no longer unanswered and the card shows recorded intent rather than a completed node

#### Scenario: Queue maintenance is stopped
- **WHEN** its derived projection cannot catch up
- **THEN** coverage is incomplete, stale rows are not actionable, and existing Factory execution/direct controls continue

### Requirement: Collaboration reads and retention preserve bounded visibility
Issue, revision, execution, result, discussion, synchronization and action reads SHALL apply current visibility before projection, counts, ordering and cursor generation, use deterministic bounded pagination, and identify observation freshness. System timeline entries SHALL contain safe facts/references rather than private inputs, prompts, provider traces, findings, secrets or transfer URLs. Dedicated sensitive-body/log reads SHALL retain independent authorization. Issue content, discussion, associations and pending intents SHALL participate in backup/restore and explicit retention/holds without changing Work evidence retention or resurrecting expired bodies through replay or backfill.

#### Scenario: Hidden Issues sort around a page boundary
- **WHEN** matching hidden Issues or executions precede visible results
- **THEN** page metadata, ordering and cursors expose only authorized matching records

#### Scenario: Retained discussion or requirements expire
- **WHEN** unheld content reaches its retention boundary
- **THEN** authorized reads/replay report unavailable bodies while required identity/provenance metadata remains and no logs or provider session recreate the content

### Requirement: Legacy Work remains compatible through resumable association
Backfill SHALL preserve existing Work/Run IDs, admission replay, input/evidence provenance and direct controls. It SHALL group legacy Work only by verified equal native identity within one Project/security scope, otherwise retain a separate Issue per Work. It SHALL not fabricate requirements revisions for legacy execution, make provider calls, enable synchronization, admit Work or emit external effects. Interrupted/repeated backfill SHALL converge to the same associations and expose honest coverage. GET requests SHALL not perform backfill or create task state.

#### Scenario: Legacy Work has no reliable external association
- **WHEN** it is backfilled without trusted native identity or retained text
- **THEN** it receives its own Issue with explicit unavailable content, retains exact original Artifact inputs, and is not merged by title or external display label

#### Scenario: Collaboration is disabled
- **WHEN** Issue/card/sync facilities are unavailable or disabled
- **THEN** existing Artifact intake, Factory/Build discovery, direct controls and ordinary CI/CD remain usable

### Requirement: Planning properties and relationships remain optional task metadata
Issues SHALL support optional organizational assignee, due date, Project labels, Project-defined type/component/size choices, bounded simple custom properties and a single same-Project parent with bounded child discovery. Property definitions SHALL expose finite supported scalar/choice types and authoritative bounds, retain referenced versions and reject reserved execution/status setters, formulas and nested executable content. Assignment SHALL use server-authorized available identities independently of worker/profile selection and authenticated mutation attribution. A deployment without a person directory SHALL advertise that condition, permit unassigned manual tasks and preserve actual service attribution without fabricated users. Definition administration and Issue edits SHALL retain separate rights, scoped replay, current-version preconditions, history and source ownership. Parent edits SHALL reject self/cyclic/foreign/hidden references atomically. Planning changes SHALL create no execution, permission grant, provider write, inferred status roll-up or mutation of already frozen Work; only explicit input selection SHALL make a property part of execution requirements.

#### Scenario: Manual task has no execution or identity directory
- **WHEN** an operator creates a task with local labels, size and due date in an unconfigured Project
- **THEN** it is saved without a provider, Factory or person-directory prerequisite, with Unassigned responsibility and no Work/Run

#### Scenario: Planning choices change after execution started
- **WHEN** the operator replaces a property definition or edits planning values after admission
- **THEN** prior revisions retain explainable values and the admitted input/scheduling snapshot stays unchanged

#### Scenario: Concurrent parent edits would create a cycle
- **WHEN** competing same-Project relationship commands would jointly make a parent cycle
- **THEN** at most a valid acyclic relationship commits and the rejected command publishes no partial history or hidden-target detail

### Requirement: Detailed run journals expose real bounded execution observations
Issue-associated execution reads SHALL expose the selected requirements revision and exact Run/Flow/Node Attempt/Build/Job hierarchy, statuses, original times, durations, available model/profile/worker facts, measured usage and safe error/result summaries. Detail SHALL use retained public event observations with stable identity/sequence and authorized existing log references, including tool/command/file-operation categories actually reported by a qualified execution adapter. The first supported detailed path SHALL be qualified through process-level event production. Unsupported categories and missing measurements SHALL be explicit; arbitrary prose/log parsing SHALL NOT manufacture events, costs or verification success. Generic rows SHALL exclude private transcripts, hidden reasoning, prompts, protected outputs, secrets and unredacted arguments/environment. Detailed content SHALL retain independent read authorization, bounds and no-store/redaction policy. Bounded continuation/reconnect SHALL retain exact execution/stream binding and expose gaps, expiration and stale coverage without a parallel execution journal or new lifecycle owner.

#### Scenario: Execution emits command and file operations
- **WHEN** the qualified adapter reports a command completion and workspace-relative file edit under one Job
- **THEN** journal detail exposes their safe typed observations, timing/result and exact authorized log references under that Job without exposing private invocation content

#### Scenario: Adapter does not provide a tool event category
- **WHEN** a retained execution has lifecycle/log records but no structured tool observations
- **THEN** its detail identifies Not reported and still provides authorized logs rather than invented tool steps

#### Scenario: Live observation reconnects after a gap
- **WHEN** the client resumes a valid journal cursor after interruption or retention loss
- **THEN** it continues the same exact stream without duplicate logical rows and identifies any unavailable range or invalid cursor explicitly

### Requirement: Code review links are exact provider-neutral observations
An Issue SHALL support multiple canonical PR/MR associations independently of its optional primary external ticket and provider. Associations SHALL retain owning Project, installed native code repository/review identity, trusted receipt or explicit reviewed attachment provenance and verified execution/candidate lineage when available. Task-key text, branch names and arbitrary URLs SHALL NOT establish authoritative association or authorize fetching an endpoint. Observations SHALL use a separately scoped installed read-only code-review capability, reuse existing connection/credential/observation boundaries and retain native details outside the Issue domain. This change SHALL qualify the concrete GitHub read path and a second fake vocabulary without requiring native GitLab/Jira adapters or a provider for manual tasks. Reads SHALL expose safe title/number/link, visible author, supported state/draft/revision/change-size/review/check facts, observation time and availability; missing facts SHALL remain unknown. Revocation/outage SHALL stop unauthorized calls and preserve retained history. Review observation SHALL create no merge, delivery, workflow move or execution.

#### Scenario: Ticket provider differs from code-review provider
- **WHEN** an authorized Issue references one ticket source and a review on another installed code repository
- **THEN** both associations retain independent identities/grants and the same card contract works with a manual unlinked task or the fake provider vocabulary

#### Scenario: Review head advances after a completed execution
- **WHEN** a fresh PR/MR observation reports another head revision
- **THEN** prior execution/candidate/check associations remain historical and are not retargeted to the new head

#### Scenario: Review-read access is revoked
- **WHEN** an observation requires a revoked code-repository read grant
- **THEN** no corresponding provider call occurs, the review section reports blocked/stale data and manual task/history/result access remains governed independently

### Requirement: Check and artifact projections preserve provenance and availability
Card result reads SHALL distinguish Factory verification/evidence from external CI, expose required-but-missing checks, bind every observation to its exact execution/candidate or review head and identify producer, state, timing, details and observation coverage. Pending, running, failed, cancelled, skipped, indeterminate, historical and unavailable outcomes SHALL remain distinct. External CI or review merge state SHALL NOT establish a Factory Decision or overall acceptance. Artifact reads SHALL group original input references, produced outputs, reports and screenshots under their real publication/subject lineage with safe name/type/size, detail provenance, retention and authorized open/download. Project-owned inputs SHALL NOT impersonate produced evidence. Previews SHALL be bounded, independently authorized and limited to safe text/verified raster content without executable HTML/SVG/scripts or provider hotlinks. Hidden/protected records SHALL be removed before metadata/counts/cursors; expired content SHALL remain unavailable without resurrection or a new upload/attachment capability.

#### Scenario: Earlier check passed for another head
- **WHEN** the card displays a newer candidate or PR/MR head
- **THEN** the earlier pass remains historical and missing required checks for the selected subject remain visible without a misleading success roll-up

#### Scenario: Operator opens a screenshot and a private report
- **WHEN** a visible screenshot and a protected report exist for the selected execution
- **THEN** only authorized screenshot metadata/content can be previewed or downloaded and the protected report does not leak through names, thumbnails, counts or cursor metadata

#### Scenario: Artifact bytes expired
- **WHEN** retained metadata refers to expired or missing content
- **THEN** the card exposes its availability condition and exact historical provenance without reconstructing bytes from a provider session or newer output

### Requirement: Issue Overview resolves the latest eligible summary per slot

The system SHALL resolve a bounded set of current summaries for the exact Issue and its associated Work and Runs in the same Project. Each slot SHALL select the most recently admitted applicable execution with an eligible accepted result. Within that execution it SHALL select the latest applicable accepted occurrence. Ties SHALL resolve deterministically. A newer execution that has yet to produce a result SHALL allow the previous applicable result to remain current. A result for superseded requirements SHALL be excluded from the current summaries and SHALL remain available through authorized historical reads subject to existing retention.

The system SHALL check current visibility of the Issue, original execution and linked resources before returning summaries or links. It SHALL use exact retained references for specifications and reviews. Hidden resources SHALL leave no visible reference or count. A previously visible resource that has expired SHALL be described as unavailable when its retained metadata is still visible.

#### Scenario: An older retry finishes after a newer accepted triage result

- **WHEN** both executions belong to the same Issue requirements and publish to the same slot
- **THEN** the newer admitted execution's accepted result remains current without adding a duplicate card

#### Scenario: Different stages contribute different cards

- **WHEN** visible accepted outcomes fill the triage and specifications slots
- **THEN** each slot has its own current conclusion and source Run

#### Scenario: Requirements change after a review

- **WHEN** the Issue requirements change after the review was accepted
- **THEN** the earlier review is available through its historical execution and excluded from current Issue summaries

### Requirement: Agent steps can fill selected Issue fields

Any ordinary agent step SHALL be able to fill a bounded selection of existing writable core and supported Project text/choice/boolean/bounded-integer/date fields. One selection of stable identities and exact definitions SHALL derive both the agent form and the permitted save set. No fixed business roles, manual source/destination mapping, copied schema or user-authored apply step SHALL be required. The trusted owner SHALL apply only the successful accepted form result for that invocation; arbitrary foreign result import, multi-source field merging and clear-operation configuration are outside scope.

The existing Issue mutation owner SHALL atomically enforce the trusted Issue association, authority/source ownership, exact definitions/types, invocation baseline, accepted form/result identity and scoped replay. Each changed field SHALL retain actual Run/node/attempt/result and definition provenance. Required values SHALL be present; omitted optional fields SHALL preserve current values. Invalid, unknown or unselected fields SHALL reject the application without partial writes or implicit clearing. Analysis acceptance and successful save SHALL remain distinguishable; only the server receipt establishes application. Lost-ack retries SHALL reuse the same accepted result/save receipt without another model invocation. System/control/evidence state keeps its separate typed owners; filling fields grants no provider write, scheduling change or downstream launch.

#### Scenario: An authorized classification is delivered twice

- **WHEN** a successful generated field-form result selecting priority and size is applied and the same current-contract operation is retried
- **THEN** the Issue retains one resulting revision and original receipt for those fields while all unrelated values are preserved

#### Scenario: An operator changes priority during triage

- **WHEN** an older outcome attempts to write priority after an intervening conflicting operator edit
- **THEN** the action reports a conflict and the Issue keeps the operator's edit

#### Scenario: Triage returns an unknown priority

- **WHEN** the analyst cannot assess priority, priority is optional and omitted from the generated form result, while the selected size is valid
- **THEN** the local action applies only the valid size update

#### Scenario: One accepted assessment updates the Issue
- **WHEN** a configured action proposes a valid component, size, priority and unresolved reproduction assessment for the same current requirements
- **THEN** the selected fields and their provenance commit together as one Issue revision without starting delivery or rewriting existing Work

#### Scenario: An older triage finishes after a newer assessment
- **WHEN** a stale classification attempts to replace a newer applicable assessment or an intervening conflicting operator edit
- **THEN** the Issue preserves the newer values and exposes the rejected application's conflict separately from the retained triage result

#### Scenario: A non-triage pipeline fills supported fields
- **WHEN** an operator selects core size and Project text/choice/boolean/integer/date fields on an ordinary agent step without role setup
- **THEN** one generated form and guarded save retain their values and provenance without manual schema, source-path mapping or apply-node configuration

#### Scenario: CI analysis supplies field values
- **WHEN** an agent receives a retained CI report through its declared ordinary inputs and completes its selected-field form
- **THEN** the same trusted save path records those field values without deriving a mapping from CI keys or making the assessment a substitute for the trusted CI verdict

#### Scenario: A form contains invalid or unauthorized values
- **WHEN** a result has an incompatible value, missing required field, unknown/unselected identity or an intervening conflicting edit
- **THEN** no selected field is partially committed and the accepted analysis remains separately inspectable under ordinary access

#### Scenario: An optional form value is omitted
- **WHEN** a selected optional field is absent from an otherwise valid form result
- **THEN** its current value is preserved without a clearing operation or fabricated assessment for that field

#### Scenario: The model claims a save that did not commit
- **WHEN** analysis succeeds but the server denies, delays or rejects its field application
- **THEN** the Issue and execution view distinguish the accepted result from pending/failed application and never present model prose as a committed save

### Requirement: Issue classification is canonical task data with attributable history
An Issue SHALL support effective classification values independently of a particular producer pipeline. Ordinary manual Issues SHALL remain valid without classification. Project property definitions and Project-owned Issue priority choices SHALL supply stable field/choice identities, types and versions shared by Issue editing, configured triage effects and execution inputs. Operators SHALL NOT have to repeat Project component, size or priority vocabularies as per-step result enums. Human-readable guidance SHALL remain distinguishable from mechanically validated field definitions.

Classification SHALL remain an optional subset of Issue attributes. Priority, component, type and size SHALL be built-in attributes with Project-owned bounded immutable choice catalogs. Configured initial choices include priorities `blocker`, `high`, `medium`, `low`; default choices do not populate Issue values. Work scheduling SHALL remain separately and explicitly mapped. Custom fields SHALL retain supported text, choice, boolean, bounded integer and date kinds with shared Project definitions and optional per-Issue values. Field selections for filling and reading SHALL address fields directly by stable identity and exact definitions without fixed business roles. One current canonical representation SHALL replace superseded numeric-priority and fixed-slot development formats; no dual reader or compatibility adapter is required.

Built-in Issue type SHALL use Project-specific choices initially `defect` and `feature_request`; built-in size SHALL use ordered Project choices initially `small`, `medium`, `large`. The catalogs SHALL apply the same stable identity, finite bounds, retirement and new-model history/replay rules. Type and size SHALL remain optional values on ordinary Issues. Selected snapshot choice definitions SHALL be retained uniformly, including configured defaults, without special omitted-list/legacy-byte fallback behavior. Field/value names SHALL infer no route. An explicit source mapping SHALL select built-in type independently of the source alias.

Changes SHALL retain actor or trusted source attribution, applicability to requirements and any relevant code/evidence subject, and an immutable history. An authorized manual edit SHALL use the same field ownership, value validation, current-version and replay rules; it SHALL NOT fabricate a triage Run or claim independently verified reproduction. Missing or unknown assessments SHALL remain explicit. Generic metadata fields named accepted, approved or ready SHALL NOT confer execution or verification authority.

#### Scenario: Projects define different components
- **WHEN** two Projects publish different component catalogs and classify their Issues
- **THEN** each Issue uses the built-in component field with only its own Project's exact active choices, independently of custom properties

#### Scenario: A manually prepared Issue has no triage Run
- **WHEN** an authorized operator supplies all classification values required by a target under the current Project definitions
- **THEN** those values are available for execution review without manufacturing an upstream execution, while the target's independent admission and evidence checks still apply

#### Scenario: Definitions evolve after an Issue was assessed
- **WHEN** a Project changes or retires a classification choice after its use
- **THEN** prior revisions remain explainable by their original definitions and new execution review reports any current incompatibility without silently remapping values


#### Scenario: Project size choices differ and evolve
- **WHEN** a Project publishes ordered custom size IDs, renames/reorders or retires them and edits an Issue
- **THEN** only its active choices may be newly selected, unchanged retired values and old revisions remain readable, and another Project does not acquire these choices

### Requirement: Classification applicability distinguishes assessment from evidence
The Issue SHALL expose whether selected classification data remains applicable to the current requirements and, for evidence-dependent claims, the selected code revision, environment and criterion. Material requirements changes SHALL make dependent assessments stale. Unrelated planning changes such as assignee or due date SHALL NOT by themselves invalidate classification. A manual override of one field SHALL retain its own attribution and SHALL NOT renew other stale assessment or evidence claims.

An assessment depending on selected comment/document materials SHALL retain those declared source identities/digests and report incompatibility when the relevant reviewed dependency changes. Unselected comments, unrelated property edits and new unselected document publications SHALL NOT renew or invalidate that assessment merely by appearing.

Explicitly configured claim/value bindings SHALL require existing independently qualified observations for proof-dependent paths. Familiar field names or values SHALL confer no evidence semantics. Model text, arbitrary IDs, user booleans and technical failures SHALL NOT establish verified claims. Missing, inaccessible, expired, inconclusive or wrong-subject evidence SHALL block the configured path or follow its declared unresolved route. Existing readers SHALL retain independent body/transcript access; no separate general-purpose policy language is required.

#### Scenario: Acceptance criteria change after triage
- **WHEN** the Issue's expected implementation behavior changes after classification
- **THEN** the affected assessment is shown as stale and cannot satisfy a target that requires a current assessment until it is explicitly refreshed

#### Scenario: Responsibility changes without changing the work
- **WHEN** only the organizational assignee or due date changes
- **THEN** the prior applicable classification remains available and no execution is started or invalidated solely by that edit

#### Scenario: Reproduction evidence refers to another revision
- **WHEN** a stored reproduced claim has no applicable evidence for the new delivery subject
- **THEN** the claim cannot bypass the configured reproduction requirements merely because the Issue field contains reproduced

### Requirement: Task documents belong to their Issue independently of shared Project documents
An authorized operator SHALL be able to create text documents for an exact Issue and publish new immutable versions from that Issue. Each publication SHALL retain its Project/Issue owner, document/publication identity, content digest, encoded size and actual actor attribution with scoped replay and retained history. Issue visibility/update authority and independent content authorization/retention SHALL govern discovery, publication and body reads. Project membership or possession of an Artifact ID SHALL NOT grant access to another Issue's document.

Issue-owned documents SHALL appear in their owning Issue's Documents view and SHALL NOT appear in Project document catalogs, discovery or step document selectors, including for a caller authorized for both owners. Project document endpoints SHALL NOT return Issue-owned metadata or bodies. Linking an existing authorized same-Project document to an Issue SHALL remain a separate explicit operation preserving its Project owner, exact publication and independent access checks. Creating or linking documents SHALL NOT implicitly select execution input, start a Run or promote an Issue document to shared Project ownership. Existing Project publications SHALL retain their owners and references.

#### Scenario: Operator creates a task-specific document
- **WHEN** an authorized operator publishes a document from an Issue
- **THEN** it is retained with that Issue as owner and listed there, absent from Project document catalogs/selectors, and not automatically selected for execution

#### Scenario: Another Issue attempts to use the attachment
- **WHEN** a caller authorized for another Issue in the same Project submits the document identity for read or material selection without the required owner scope
- **THEN** access is denied without exposing metadata/content or associating the document with the other Issue

#### Scenario: Project document access is used for an Issue attachment
- **WHEN** a caller requests an Issue-owned document through Project document discovery or a Project content endpoint
- **THEN** it is not listed or returned even if the caller can otherwise access the owning Issue

#### Scenario: Issue document publication is retried
- **WHEN** an authorized publication committed but its acknowledgement was lost and the exact operation is replayed in its original scope
- **THEN** the original Issue-owned publication is returned without another version, another owner or a Project catalog entry

### Requirement: Issues retain explicit selections of comments and owned or linked documents
An authorized operator SHALL be able to select retained same-Issue comments, exact same-Issue document publications and explicitly linked exact same-Project document publications as bounded Issue materials. A selection SHALL retain source kind, exact source/owner identities, content digest, safe attribution and immutable Issue history through existing current-version, ownership and scoped replay rules. A document reference SHALL also retain its exact publication/Artifact identity and encoded size. There SHALL be at most 32 distinct material entries per Issue across source kinds; duplicates, cross-Issue/foreign references, forged owners/digests and inaccessible selections SHALL be rejected atomically. Generic lists SHALL expose safe metadata only, with independently authorized body reads.

Existing operator discussion SHALL remain the comment body owner; document publications SHALL retain their actual Issue or Project owner. Comment append and document creation/publication SHALL NOT automatically select material or start execution. Explicit selection/replacement/removal SHALL change only the Issue's reviewed references, never transfer document ownership or delete source content. New document publications SHALL NOT retarget an existing selection or alter retained history and admitted snapshots. Old Issues SHALL decode with empty selections and SHALL require no document or comment setup.

#### Scenario: Operator attaches a Project document
- **WHEN** an authorized operator selects a visible exact published Project document for the reviewed Issue revision
- **THEN** one Issue mutation retains its Project-owned exact reference and original receipt without copying an editable body, attaching it to every pipeline or starting execution

#### Scenario: Operator selects an Issue-owned document
- **WHEN** an authorized operator selects an exact document publication owned by the reviewed Issue
- **THEN** the Issue retains its owner/publication identity and digest as material without adding a Project document or admitting an execution

#### Scenario: A new document publication follows attachment
- **WHEN** changed content is published for an Issue-owned or linked Project document already selected by an Issue
- **THEN** the Issue retains its earlier exact reference until explicit replacement and prior revisions remain explainable

#### Scenario: A selected reference is removed
- **WHEN** an authorized operator removes a document from the current material selection
- **THEN** source ownership/content, historical references and admitted snapshots remain unchanged under their retention rules

#### Scenario: A comment is posted without input selection
- **WHEN** an operator appends a comment or reply to an Issue
- **THEN** discussion records it under the existing contract while the Issue's material selection and all admitted inputs remain unchanged

#### Scenario: Material selection exceeds its scope or bounds
- **WHEN** a mutation includes a hidden, cross-Issue or foreign source, forged owner, mismatched digest, duplicate entry or more than 32 selections
- **THEN** it fails without a partial association, source-body disclosure or execution side effect

### Requirement: Configured Delivery pull requests are monitored without execution capacity

The Server SHALL periodically observe PRs enrolled from an exact confirmed
Delivery receipt and an enabled continuation policy. Each monitor SHALL bind the
owning Project and Issue, installed repository, native PR identity and read
grant. Polling, provider retries, waiting for human review and waiting for checks
or merge SHALL consume no Run slot, Build, Agent or model tokens. The Server
SHALL preserve polling state across restarts and respect configured polling
limits and provider backoff.

#### Scenario: An open PR is waiting for checks or review

- **WHEN** Delivery publishes an open PR and its continuation policy is enabled
- **THEN** the original Run remains completed, periodic observations update the Issue and waiting allocates no execution capacity

#### Scenario: GitHub approves, closes or merges a monitored PR

- **WHEN** the current PR head is approved
- **THEN** the monitor continues observing relevant checks and waits for manual merge
- **AND** a later observation of closure or merge stops periodic polling and prevents further automatic rework on that PR

#### Scenario: The reader is unavailable or loses authority

- **WHEN** a provider response is unavailable, rate-limited or outside the current repository read grant
- **THEN** the Issue retains its previous authorized observation with a stale, unavailable or blocked state
- **AND** existing observation evidence confers no new admission authority

### Requirement: Pull request rework signals are bound to an authorized current head

An eligible signal SHALL be a submitted change request by a human reviewer
with current configured authority, or a completed failure classified as a test
defect by the configured policy for a required check and its authorized
producer. The Server SHALL bind each signal to its stable provider identity,
repository, PR and exact observed head. It SHALL distinguish a superseded
check execution, provider or environment failure, incomplete coverage and a
confirmed test failure. Ordinary comment text and manually attached PRs
SHALL confer no automatic admission authority.

#### Scenario: A check retry succeeds on the same head

- **WHEN** a required check's earlier result failed and its verified final retry passed before the rework intent was frozen
- **THEN** the old failure remains historical and the final pass supplies no rework trigger

#### Scenario: A failure or change request belongs to a different head

- **WHEN** a result is historical, its provenance cannot be verified or the PR head changes before admission
- **THEN** the Server preserves the authorized evidence and reassesses eligibility on the current head before committing a Run

#### Scenario: A read cannot prove a code defect

- **WHEN** a required check is pending, missing, skipped, cancelled, infrastructure-failed or indeterminate
- **THEN** the Issue shows its observed status and the Server creates no code rework solely on that basis

#### Scenario: An Issue has a manually attached PR

- **WHEN** the ordinary review reader observes an attached PR without confirmed Delivery provenance and an enabled matching policy
- **THEN** its normal observation history remains available and reads have no automatic execution effect
