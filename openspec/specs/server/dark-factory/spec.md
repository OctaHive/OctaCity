# Dark Factory Specification

## Purpose

Defines the opt-in Dark Factory lifecycle that turns provider-neutral coding work into an exact, independently evaluated and safely delivered candidate while preserving ordinary CI/CD as a complete standalone product mode.

## Requirements

### Requirement: Independent CI/CD and Dark Factory modes
OctaCity SHALL continue to accept and execute ordinary CI/CD Triggers and Builds without a Factory Configuration, model provider, coding harness, Factory Run, or delivery adapter. Dark Factory SHALL be an opt-in application lifecycle above ordinary immutable Builds and SHALL NOT introduce a second Job execution path, a special Agent kind, or a different lease protocol.

#### Scenario: Deployment has no factory configuration
- **WHEN** an operator runs an ordinary Build in a deployment with no configured model or factory adapter
- **THEN** the Build uses the existing Build, Attempt, Job, Agent, Octa, Result, and audit contracts without creating a Factory Run

#### Scenario: Factory mode is enabled for one project
- **WHEN** a Project enables a Factory Configuration
- **THEN** other Projects and ordinary Build commands remain independent of that configuration and its provider availability

### Requirement: Versioned Factory Configuration
The server SHALL store Factory Configurations as immutable versions owned by one Project. A version SHALL bind admission rules, the exact root Flow Definition and its reachable version closure, the schema catalogue, configured Build and action selections, budgets, WIP limits, permission policy, named pool policies, and enabled state. Capability-specific Decision Signal, evaluator, rework, delivery and rollout policies SHALL be selected by the nodes that use them rather than mandatory fixed-stage fields in the common configuration. A Factory Run SHALL retain the exact version accepted at admission and SHALL NOT observe later replacements.

#### Scenario: Factory Configuration is replaced
- **WHEN** an operator publishes a valid replacement using the current-version precondition
- **THEN** later Work may use the replacement while admitted Factory Runs retain their original immutable configuration

#### Scenario: Configuration references an unavailable capability
- **WHEN** a proposed configuration requires a plugin, execution guarantee, permission control, evaluator, or delivery capability that cannot be selected under Project policy
- **THEN** the server rejects the version before it can admit Work

### Requirement: Immutable nested Flow Definitions use bounded typed primitives
The server SHALL represent factory behavior as immutable versioned Flow Definitions composed from a closed set of node kinds. Executable nodes SHALL be limited to ordinary Build or command execution, a schema-bounded reasoning call, and a provider-neutral Decision Signal call. Orchestration nodes SHALL be limited to deterministic gates, bounded fan-out and join, human gates, trusted actions, and calls to exact nested Flow Definition versions. A definition SHALL declare its entry node, typed inputs and outcomes, transitions, failure routes, budgets, permission profiles, Context projections, terminal outcomes, and exact subflow references.

Definition validation SHALL reject unknown or provider-created node kinds or edges, incompatible schemas, unreachable required nodes, missing terminal outcomes, cycles without explicit bounded repeat semantics, recursive subflow closures, and any graph whose maximum depth, node count, fan-out, repeat count, budget, or WIP cannot be proven within configured bounds. Admission SHALL persist those exact bounds with the immutable reachable closure. A running Flow Run and every restart SHALL revalidate against the persisted bounds and SHALL NOT substitute defaults or discover newer subflow versions.

Logical steps SHALL use operator-defined node keys rather than a closed enumeration of business stages. A deterministic-gate binding SHALL pin an exact policy identity and bounded structured parameters inside the definition digest; the selected policy adapter SHALL validate its parameter and output contracts. An operator SHALL be able to add a logical step using an existing primitive and installed execution capability by configuring its name, profile or policy, parameters, typed outcomes and transitions without modifying the interpreter. Requirements settings SHALL belong to the selected gate rather than a global requirements phase field.

Triage, research, requirements and subsequent logical stages SHALL be supplied node/flow configurations rather than dedicated execution implementations. One generic node input/result envelope, bounded configured data-contract validator, declarative gate evaluator, retained-result journal and ordinary Build adapter SHALL serve those configurations. Runtime dispatch, admission and persistence SHALL NOT contain phase-name switches, phase-specific journals or required phase fields. New logical steps SHALL NOT require a new Rust input/result type or runtime registration. Technical adapters MAY implement capabilities, while permissions, provenance, fencing, context protection and hard execution bounds SHALL remain unconditional runtime checks.

Configured gate predicates SHALL be limited to typed comparisons, existence, bounded boolean composition and bounded array quantification over explicitly projected schema-validated observations and independently accepted facts. Missing required facts SHALL fail closed. An ordered rule set SHALL select only declared finite outcomes and SHALL declare a fallback. No configuration SHALL execute arbitrary code or allow provider-authored rules, accepted-evidence flags or transitions. Admission SHALL freeze schemas, profiles, parameters, predicates, projections and named pool policies as exact immutable identities.

Provider-neutral Flow graph structure and algorithms SHALL initially be implemented as a deterministic pure module private to the OctaCity Factory core. The module SHALL be limited to canonical node and edge structure, structural validation, traversal, reachability, component and cycle facts, topological ordering of acyclic projections, and bounded structural measurements. It SHALL NOT own plugins, commands, Builds, Flow node kinds, schemas, context or data authority, permissions, budgets, retries, persistence, fencing, side effects, or transition decisions. Octa SHALL remain unchanged and continue to reject cyclic task DAGs, while the Factory adapter MAY accept only cycles whose explicit bounded-repeat semantics satisfy Factory policy and SHALL record their realized execution as append-only attempts and cycles. Any later shared-kernel extraction SHALL require a separately reviewed change based on at least two working consumers and SHALL NOT be a dependency or release commitment of this change.

#### Scenario: Nested Flow Definition is replaced
- **WHEN** an operator publishes a replacement for a subflow used by an admitted Factory Run
- **THEN** the admitted run continues with its pinned subflow version while later runs may use the replacement

#### Scenario: Operator adds a named logical gate
- **WHEN** an operator declares a new node name with an installed deterministic policy, bounded parameters and transitions for its typed outcomes
- **THEN** the immutable definition retains that binding and the interpreter routes by the declared outcomes without inferring business behavior from the node name

#### Scenario: Operator introduces a logical stage through configuration alone
- **WHEN** an operator adds an `accessibility_audit` node using an existing reasoning Build capability, a new bounded result schema, configured prompt and parameters, and declarative transitions
- **THEN** the same execution adapter and generic result journal run and restore the node without a Rust stage type, a phase-specific adapter or changes to the runtime

#### Scenario: Configured business stages use the common runtime
- **WHEN** supplied triage, defect/feature research and requirements decision configurations execute through the generic node interface
- **THEN** their eligibility, reproduction, accepted-contract and terminal outcomes preserve evidence and provenance checks without dedicated triage/research/requirements runtime or storage paths

#### Scenario: Provider proposes an undeclared transition
- **WHEN** a reasoning or Decision Signal result names a node or edge absent from the current Flow Definition
- **THEN** the result cannot change control state and deterministic policy rejects or escalates the node attempt

#### Scenario: Flow graph cannot prove bounded execution
- **WHEN** a proposed definition contains recursive nesting, unbounded repetition, or fan-out without a hard maximum
- **THEN** the server rejects the definition before it can become selectable by a Factory Configuration

#### Scenario: Factory structural validation remains locally owned
- **WHEN** a Factory definition is checked against a provider-neutral conformance fixture that also documents comparable Octa and Job graph semantics
- **THEN** the Factory adapter obtains deterministic structural facts from its private pure module, without importing Octa graph code, invoking another runtime, or importing Job execution state

#### Scenario: Server resumes a Flow after process loss
- **WHEN** an active Flow Run is reclaimed after the server process loses all memory
- **THEN** the server resumes only from its authoritative persisted Flow, attempt, fence, and outbox state and does not depend on an Octa executor instance or graph scheduler state

### Requirement: Provider-neutral Work admission
The server SHALL accept bounded Work Submissions through versioned Work Source adapters and normalize accepted input into an immutable Work Envelope containing a scoped source identity, Project-owned subject, task artifact, process criteria or explicitly selected acceptance input, specification references, priority, risk, and bounded provider metadata. The subject SHALL distinguish an exact repository-backed subject from an explicitly repository-free Project/input subject. Admission SHALL authenticate the source where required, apply Project visibility and Factory policy, and durably deduplicate one Factory Run per scoped Work identity. When a repository subject is selected, admission SHALL resolve its allowed base reference to an exact immutable revision. A repository-free submission SHALL require no synthetic Repository, branch or empty checkout. Source-authored implementation acceptance SHALL remain separate from process-completion criteria.

#### Scenario: Source retries the same Work Submission
- **WHEN** an authenticated source repeats a submission with the same scoped identity after losing its response
- **THEN** admission returns the existing Factory Run without resolving mutable source state or creating another run

#### Scenario: Repository reference cannot be resolved safely
- **WHEN** an accepted submission names a mutable reference that cannot be resolved under the selected Repository policy
- **THEN** no Factory Run is admitted for ambiguous source state and the failure is reported without executing repository code

#### Scenario: Work needs only documents and reasoning
- **WHEN** an authorized submission selects a repository-free pipeline with exact task, criteria and document inputs
- **THEN** ordinary admission retains one Project-scoped Work/Run without a Repository, VCS lookup or fabricated revision

### Requirement: Typed triage and deterministic phase-ready pools
A Factory Configuration SHALL be able to select a two-phase nested triage flow. The eligibility phase SHALL produce an immutable Eligibility Result from typed duplicate candidates and Project-fit observations with exact provenance. Deterministic policy SHALL map that result only to declared rejection, escalation, or classification outcomes. The classification phase SHALL produce one immutable Triage Result containing `defect` or `feature_request` Work kind, component, severity, size, risk, dependencies, preliminary defect reproducibility, and a recommended route from the finite outcomes declared by the Flow Definition.

Declared route outcomes SHALL be able to include research, requirements, protected test authoring, development, verification-only, already-fixed resolution, escalation, and rejection. Deterministic policy SHALL validate the recommendation against Work kind, risk, accepted evidence, budgets, and the pinned configuration before committing a route. A reasoning or Decision Signal result SHALL NOT commit eligibility, resolution, pool membership, or routing itself.

The server SHALL expose durable phase-ready pools derived from authoritative Flow Run state. Selection from a pool SHALL be deterministic under configured severity, Project priority, age, dependency readiness, required capability, WIP, and budget rules and SHALL preserve the selected policy and input digests. The first root successor SHALL use its accepted triage route's pool; subsequent queued nodes SHALL declare an immutable pool key resolving to the admitted configuration's exact policy and capabilities. Unknown or conflicting bindings SHALL fail admission, and missing or substituted bindings SHALL fail publication without inferring a pool from a node name or kind.

#### Scenario: Duplicate is rejected before classification
- **WHEN** the eligibility phase identifies an accepted duplicate candidate under the configured duplicate policy
- **THEN** deterministic policy records the duplicate resolution and does not dispatch classification or later development work

#### Scenario: Eligible defect needs deeper reproduction
- **WHEN** classification accepts a defect whose preliminary reproducibility is inconclusive and whose declared route is research
- **THEN** the server places the Work in the research-ready pool with the exact Eligibility Result and Triage Result provenance

#### Scenario: Existing change already satisfies the ticket
- **WHEN** classification evidence satisfies the configured `already_fixed` outcome
- **THEN** deterministic policy records that typed resolution without dispatching requirements or implementation

#### Scenario: Small Work bypasses specification authoring
- **WHEN** the triage result classifies admitted Work within the configured specification-bypass bounds
- **THEN** deterministic routing proceeds to Accepted Work Contract creation without creating a requirements-authoring node attempt or skipping later declared gates

#### Scenario: Several items are ready for the same bounded capacity
- **WHEN** multiple Flow Runs satisfy a phase-ready pool and capacity admits fewer than all of them
- **THEN** the server selects them in the configured deterministic order and records the selection evidence

#### Scenario: An unrelated Run is handing off a PR update
- **WHEN** a queued Run has an active, committed PR write handoff and independent Work is ready
- **THEN** selecting that Work SHALL progress without waiting for the guarded candidate's Run lock, including when admission becomes visible during selection. Selection SHALL recheck handoffs before claiming. If a necessary row is busy, the worker SHALL defer that policy while letting other policies proceed
- **AND** a handoff or cursor observation that changes during selection SHALL defer only that policy. An inconsistent replay of the same selection request identifier SHALL still conflict
- **AND** the continuation SHALL reconsider higher-priority Work when a live entry, its dependency, its handoff or a current capacity reservation changes. An undispatched profile whose selection window expires SHALL release its reservation even under a live Run lease or an unrelated Run lock. Expiry and attempt admission SHALL be mutually exclusive for that selection. A committed attempt SHALL retain capacity until completion or confirmed stop. Retained completed selections SHALL NOT influence continuation
- **AND** PostgreSQL SHALL check the selected profile deadline after locking the reservation for admission
- **AND** periodic expiry and capacity selection SHALL read current reservations. Capacity selection SHALL look up Run visibility and retained selection receipts by identity. It SHALL check expiry under the reservation lock. If the global WIP limit or a required pool budget leaves no capacity, it SHALL record an empty pass without reading candidate journals. Candidate qualification SHALL still enforce the configured Run and profile limits
- **AND** the store SHALL update reservations in the same transaction as the selection receipt or Run journal. A pending reservation SHALL follow its Flow cycle, and a dispatched reservation SHALL follow its exact Attempt. An upgrade SHALL preserve original deadlines, admitted attempts, selection replay and the policy-ordered index used by older selectors. An older worker writing a receipt or Run journal after the upgrade SHALL maintain the same reservation state as a new worker

#### Scenario: A worker commits a profiled Build intent
- **WHEN** a worker appends a Build intent with a selected or inherited profile, with or without a phase reservation
- **THEN** PostgreSQL SHALL check the exact Attempt deadline at commit, including for an older worker. A failed check SHALL roll back the Attempt, budget charge and any dispatch marker
- **AND** a technical retry SHALL use its own Attempt deadline even when its new input has no separate profile selection

### Requirement: Defect and feature research are isolated typed subflows
A Factory Configuration SHALL be able to route an accepted Triage Result into an immutable Research Flow with its own Context projections, model or command profile, budgets, permissions, attempts, and typed outcomes. A defect research branch SHALL bind the exact subject, symptoms, environment contract, and prior observations and SHALL produce deterministic reproduction evidence plus one declared outcome such as `reproduced`, `intermittent`, `environment_specific`, `cannot_reproduce`, or `needs_human_input`. A feature research branch SHALL produce a bounded proposal Artifact containing source references, assumptions, alternatives, and unresolved questions.

Research output SHALL remain a schema-validated retained common node result whose payload does not itself grant transition authority. Deterministic policy SHALL map it only to declared requirements, protected test-authoring, verification, escalation, rejection, or terminal-resolution routes. Research prose SHALL NOT make Work implementation-ready, replace required reproduction evidence, widen authority, or create an undeclared transition. Mutable external and repository discovery included in research SHALL be frozen into the Context Manifest and applicable Retrieval Receipts.

Research SHALL use the same ordinary Build creation boundary and generic Flow/Node Attempt identities as other Flows. Per-node profiles SHALL pin the model or command, task, plugin, Build Configuration and result output. Build priority SHALL be frozen in persisted intent and checked against the observed immutable Build. Configured node generations SHALL identify repeated executions independently of their payload contents. Ordinary Build dispatch and retry provenance and measured usage SHALL remain distinct from logical Flow node numbers, including intervening deterministic gates. Trusted output verification SHALL attest the full schema version and digest of exact bytes; neither a report format name nor a requested schema SHALL constitute evidence of schema validation. Restart SHALL replay the same operation; ordinary Build retries SHALL preserve the owning Node Attempt's aggregate resource ceiling and deadline. Execution failure or cancellation SHALL NOT be interpreted as a negative reproduction observation.

Research SHALL use the common bounded node input/result envelopes and exact immutable schema references. Restoration SHALL reject substituted generation, subject, source identities or output provenance without a research-specific wire contract.

#### Scenario: Stronger defect research reproduces the failure
- **WHEN** a defect research node using its pinned model and budget publishes valid reproduction evidence for the exact subject
- **THEN** deterministic policy records the typed `reproduced` outcome and follows only the declared successor route

#### Scenario: Defect cannot be reproduced within bounds
- **WHEN** completed deterministic checks retain a negative reproduction observation and the finite research budget is exhausted
- **THEN** the observation remains distinct from execution failure, missing inputs and human escalation, while pinned policy selects the declared exhaustion route without silently continuing to implementation or assigning an external status

#### Scenario: Feature research produces a proposal
- **WHEN** a feature research node completes with a schema-valid proposal, sources, assumptions, and unresolved questions
- **THEN** the proposal is retained as an exact bounded Artifact and cannot authorize implementation until the declared requirements or acceptance gates complete

#### Scenario: Research returns Work to a configured phase-ready pool
- **WHEN** manually admitted Work completes eligibility, classification and an optional pinned defect or feature Research Flow, and deterministic gates project its accepted handoff to a declared root successor
- **THEN** the server publishes and selects that exact node under its immutable declared pool binding and frozen configured policy with the predecessor output digest, schema, accepted severity, capabilities and dependencies, while rejecting substituted pools, inputs and terminal targets

#### Scenario: Research resolution survives execution recovery
- **WHEN** a research Build response is lost or an ordinary Build retries, and a replacement fenced owner restores the frozen intent against durable Flow history
- **THEN** the same bounded Node Attempt and Build operation identity are preserved, accepted verification or terminal evidence remains separately required, and a declared root terminal resolves dependency readiness without an implementation dispatch or a research-specific lifecycle state

### Requirement: Flow actions are configurable plugin extensions
Any Flow SHALL be able to compose ordinary `trusted_action` nodes with exact immutable plugin identities, plugin-defined action keys, bounded structured parameters and finite declared results. Adding a plugin action SHALL NOT require a new primitive kind, a Research-specific executor or connector-specific Flow logic. Plugin validation SHALL precede effects; plugins SHALL enforce the scoped permissions, budgets and deadline and deduplicate repeated execution by stable operation identity. Only the owning Flow SHALL authorize readiness, persist attempts and commit completion/routing.

Setting a Work source status SHALL be one reusable action whose status value is operator-configurable, independent of the research observation vocabulary. The selected connector SHALL translate that arbitrary value into its source representation, such as a GitHub label or a Jira native status. External source state SHALL remain non-authoritative, and projection failure SHALL NOT roll back accepted research or authorize an internal transition.

The action adapter SHALL reject an absent exact plugin permission before dispatch. Status requests SHALL preserve the frozen permission set through the connector boundary; the connector SHALL enforce applicable hosts, credential profiles and other grants before external effects and SHALL fail closed on unenforceable authority.

#### Scenario: Research completes with a configured source status
- **WHEN** declared Flow transitions select a status action with an operator-chosen value after accepted Build observations
- **THEN** the exact selected connector receives that value with stable idempotency and source identity, without a hardcoded mapping from `cannot_reproduce` or another research observation

#### Scenario: Another plugin adds a completion action
- **WHEN** an operator publishes a trusted-action binding for another installed plugin and its declared result contract
- **THEN** the same Flow action boundary executes it without changing Research or adding a primitive kind, and rejects substituted plugin versions or undeclared results

### Requirement: Durable code-owned Factory lifecycle
The server SHALL drive Factory Runs by interpreting their pinned Flow Definition closure into explicit persisted Flow Runs and Node Attempts. Program code SHALL own every node creation, nested-flow call and return, loop, branch, join, retry, timeout, budget check, and stop condition. A model result SHALL be treated only as a schema-validated typed value and SHALL NOT create a node, follow an undeclared edge, skip a required gate, or directly complete a Factory transition.

Factory Configuration publication and admission SHALL require an explicit pinned Flow Definition closure and SHALL NOT synthesize a graph from stage roles. An operator-authored Flow SHALL NOT require implementation, validation or evaluation roles. Production reconciliation SHALL require a configured Flow coordinator and SHALL NOT use a second fixed-stage lifecycle decision. A root terminal SHALL atomically retain its exact arbitrary key and complete the Run under current ownership; the store SHALL reconstruct terminal authority from the admitted graph and retained results. Replay SHALL return the retained resolution without another transition.

#### Scenario: Configuration omits the root Flow
- **WHEN** publication or admission has no explicit pinned root Flow
- **THEN** the request fails closed without inventing implementation, validation, evaluation or rework nodes

#### Scenario: An operator-defined terminal finishes across restart
- **WHEN** accepted results select an arbitrary terminal declared by the pinned root graph
- **THEN** the exact terminal and technical Run completion commit atomically, a fabricated terminal is rejected, and recovery returns the same resolution without appending another completion

#### Scenario: Harness claims success before validation
- **WHEN** an implementation harness reports a completed result but required validation has not run
- **THEN** the Factory Run advances only to the program-selected validation stage and cannot become accepted or delivered

#### Scenario: Required branch does not complete
- **WHEN** one required parallel evaluator times out or returns an invalid result
- **THEN** the deterministic join policy records the failed branch and applies its configured retry or escalation rule

### Requirement: Provider-neutral Decision Signals are bounded non-authoritative inputs
The server MAY request probability-backed Decision Signals through a provider-neutral versioned port for `routing`, `tool_risk`, and `profile_selection` purposes. A request SHALL contain bounded redacted canonical state, versioned typed questions with finite answer or score domains, subject and policy digests, deadline, budget, and a stable logical identity. Provider capability discovery SHALL identify supported purposes, question kinds, input media, limits, data-handling class, exact adapter and model version, and probability or confidence semantics without exposing provider wire types to the factory core. JEV SHALL be the initial adapter, and another decision-model or Decisions API adapter SHALL be replaceable through immutable Factory Configuration rather than domain changes. Purpose-specific consumers SHALL retain their own criteria, capability qualification, calibration, validation, and application policy; the common provider bridge SHALL NOT own a universal selection or lifecycle decision engine.

Every completed or terminal request SHALL produce an immutable Decision Signal Receipt that binds the canonical input, question-set and policy digests, exact provider, adapter and model identities, typed answers, probability or confidence semantics, usage, terminal classification, and consuming deterministic disposition. An admitted Factory Run SHALL retain its selected exact identities even after configuration replacement. Unknown-response recovery and replay SHALL reuse or observe the recorded receipt and SHALL NOT silently query a different model for the same logical decision.

#### Scenario: Provider is replaced for later runs
- **WHEN** an operator publishes a new Factory Configuration selecting another compatible decision-model adapter or exact model version
- **THEN** later Factory Runs use the replacement while admitted runs retain their original provider, model, questions, policy, and receipts

#### Scenario: Decision Signal call cannot be reproduced safely
- **WHEN** the configured provider times out, returns an invalid result, lacks a required capability, falls below its calibrated confidence floor, or has an unknown outcome with no observable receipt
- **THEN** deterministic policy applies the configured fail-closed denial or escalation and does not substitute another model implicitly

#### Scenario: One installed provider serves distinct consumers
- **WHEN** routing and profile-selection requests use the same installed provider adapter
- **THEN** they share the bounded provider transport and receipt contract but retain separate purposes, answer mappings, calibration, consuming policies, and operation identities

#### Scenario: Profile selection receives a failed signal
- **WHEN** a profile-selection request cannot produce an accepted consuming recommendation
- **THEN** its failed signal is retained and the stage applies its separately pinned reserve-profile or manual-selection policy without treating that recovery as provider approval

### Requirement: Decision Signals can select only declared Factory routes
A routing Decision Signal SHALL receive only the finite outgoing route choices declared for the current node by the immutable Flow Definition. Deterministic routing policy SHALL combine the recorded signal with authoritative lifecycle state, budgets, required gates, and configured thresholds to follow one declared edge, use a declared fallback, or escalate. A provider result SHALL NOT name or create an undeclared node, skip a required validation, evaluation, delivery, promotion, or human-review gate, change a hard budget, or directly commit a Factory transition.

#### Scenario: Routing provider returns an undeclared answer
- **WHEN** an adapter returns a route absent from the request's finite choice set
- **THEN** the result is invalid, no transition is committed, and fail-closed policy denies or escalates the routing request

#### Scenario: Routing confidence is sufficient in bounded control
- **WHEN** an exact provider/model policy in `bounded_control` mode returns a declared route that satisfies its calibrated threshold and margin rules
- **THEN** deterministic policy may commit that declared edge only if every mandatory lifecycle invariant and budget still permits it

#### Scenario: Routing policy is in shadow mode
- **WHEN** a Decision Signal profile is configured as `shadow`
- **THEN** the server records comparison evidence while the deterministic baseline selects the route and the signal cannot alter execution

### Requirement: Append-only Flow and Node Attempts with fenced ownership
Every Flow Run node SHALL have monotonically numbered append-only Node Attempts with immutable input digests, selected Build or provider identities, owner, deadline, fence, terminal observation, and consumed budget. A retry, bounded repeat, requirements correction, or implementation rework SHALL create a new attempt or append-only Workflow Cycle and SHALL NOT rewrite prior history. Only the current fenced owner SHALL publish a transition or consume the next node budget.

#### Scenario: Stale reconciler completes after takeover
- **WHEN** an old owner submits a Node Attempt completion after another server replica has acquired a newer fence
- **THEN** the store rejects the stale completion and preserves the current Factory Run state

#### Scenario: Node retry is permitted
- **WHEN** a retryable infrastructure failure occurs within the recorded attempt and budget limits
- **THEN** the reconciler creates a new Node Attempt with the same immutable subject and preserves the failed attempt

### Requirement: Build-backed flow nodes execute as ordinary Builds
A command, implementation, validation, evaluation, or rework Node Attempt SHALL create or select ordinary immutable Builds through the existing Build application. The Factory Run SHALL record exact Build, Attempt, Job, configuration version, effective policy, output and terminal-observation references, together with the step's exact selected code resources or explicit source-free mode. Factory coordination SHALL observe authoritative Build state and SHALL NOT duplicate Job DAG orchestration, placement, lease, cancellation, retry, event or output truth. A repository-free reasoning step SHALL use qualified source-free ordinary execution rather than a dummy repository or a separate executor.

#### Scenario: Implementation node starts
- **WHEN** the reconciler admits an implementation Node Attempt
- **THEN** it creates one causally linked ordinary Build whose immutable input contains the exact selected code revision and narrowed Factory execution intent

#### Scenario: Build is cancelled outside the factory view
- **WHEN** an operator cancels a Factory-owned Build through the existing Build API
- **THEN** the Factory reconciler observes the authoritative terminal state and applies the configured stage failure policy without inventing a second Build state

#### Scenario: Reasoning step has no code input
- **WHEN** its declared inputs consist of retained text and accepted result fields and its installed capability supports source-free execution
- **THEN** its ordinary Build performs no repository lookup, checkout or code mount and retains normal lease, output, cancellation and retry semantics

### Requirement: Immutable Factory Task Envelope and Codex execution
Each reasoning or Build-backed node SHALL receive an immutable versioned Factory Task Envelope containing Flow Definition, Flow Run, Work, node and attempt identities, its Project/input subject and exact selected resource subjects, mode, task and specification artifact references, Context Manifest identity and digest, prior typed findings, permissions, budgets, expected result schema, deliverables, and policy, prompt, plugin, executable, model and input digests. A code resource SHALL identify its exact repository revision or accepted candidate; absence SHALL be explicit. When a node uses a Role Profile, the retained invocation SHALL additionally bind any selected controlling Project rules, exact role/profile versions, selection record, effective supported runtime/model/thinking settings, ordered instruction layers, explicit environment/CLI settings, authorized MCP/integration bindings, complete retained skill bundle dependencies and execution-package digest. Secret values SHALL remain behind the existing credential boundary rather than enter this retained content identity. The first reasoning implementation SHALL execute Codex through the official pinned Octa task and generic runner protocol; OctaCity server and Agent protocols SHALL NOT contain Codex-specific request, event or result types.

#### Scenario: Codex implementation is dispatched
- **WHEN** a valid Task Envelope selects the pinned Codex implementation capability
- **THEN** the trusted boundary compiles it to a normal Octa task with explicit prompt, result schema, environment mappings, exact selected resources and deliverables and records those identities in provenance

#### Scenario: Pinned executable is unavailable or incompatible
- **WHEN** the selected Agent cannot prove the required Codex plugin or supported executable identity
- **THEN** the Job is not started and no prompt, secret or workspace record is exposed to that executable

#### Scenario: Profile package changes between selection and compilation
- **WHEN** materialized role, skill, instruction, runtime/model/thinking, environment/CLI, resource or MCP/integration-binding content differs from the retained invocation identity
- **THEN** the ordinary Build cannot execute under the substituted package and recovery retains the original binding

### Requirement: Deny-by-default Factory permissions
The effective Factory Permission Set SHALL be the intersection of the immutable Factory Configuration, Task Envelope, effective Project policy, local Agent grants, and enforceable backend capabilities. It SHALL independently constrain plugin and executable identities, tools, commands and bounded arguments, child processes, read and write roots, mount modes, network hosts, secret and workload-identity profiles, resources, and output capabilities. Unknown permissions, broader child requests, or unenforceable restrictions SHALL fail closed before spawn or before the corresponding protected operation, without fallback to a weaker execution mode.

#### Scenario: Harness requests a host outside the allowlist
- **WHEN** a coding task attempts network access to a host absent from its effective restricted network policy
- **THEN** the backend denies the operation and the permission cannot be widened by repository text, prompt output, or harness result

#### Scenario: Backend cannot enforce a required path restriction
- **WHEN** a candidate Agent otherwise matches placement but its backend cannot enforce one required filesystem or descendant-process restriction
- **THEN** placement or pre-spawn admission rejects the Job instead of running it on Host or omitting the restriction

### Requirement: Trusted immutable ChangeSet capture
After a writable requirements, implementation, or rework Build, a trusted capture boundary SHALL compare the owned workspace to the exact predecessor revision, validate resolved paths, symlinks, changed-path policy, file count, byte bounds, forbidden content, and provenance, and produce an immutable ChangeSet with exact predecessor and candidate identities, content digest, changed-path summary, Node Attempt identity, candidate purpose, and artifact references. Harness output SHALL NOT be accepted as the authoritative ChangeSet identity.

#### Scenario: Valid implementation changes files
- **WHEN** a successful implementation Build leaves allowed bounded changes in its owned workspace
- **THEN** trusted capture creates one immutable candidate and subsequent nodes address that exact candidate digest and revision

#### Scenario: Change escapes the owned workspace
- **WHEN** capture observes traversal, an unsafe symlink, a forbidden path, excessive output, or secret material
- **THEN** capture rejects the candidate, publishes no accepted ChangeSet, and records a typed security failure

### Requirement: Requirements cycles preserve exact candidate lineage
A requirements flow SHALL support a deterministic specification-bypass branch under immutable configured size bounds and a requirements-authoring branch outside those bounds. The pinned Flow Definition SHALL explicitly select whether independent requirements review is required; omitting that invocation SHALL NOT omit the declared downstream code-review and validation gates. Before bypassing specification authoring, the server SHALL freeze an Accepted Work Contract containing the immutable Work Envelope, accepted Eligibility and Triage Results, acceptance criteria, exact base, required Research Handoffs, policy digest, and provenance. The Accepted Work Contract SHALL feed the same declared protected test-authoring, implementation, review, and verification gates as an accepted specification unless the pinned Flow Definition explicitly omits one.

For larger feature Work, requirements authoring SHALL create a new specification or change with acceptance criteria and declared design, performance, security, UI, compatibility, and operational requirements as applicable. For a defect, requirements authoring SHALL identify or amend the violated specification and SHALL record regression acceptance criteria. Accepted requirements SHALL be captured as an exact immutable ChangeSet, linked to the admitted Work and original base, and SHALL be the only specification candidate that can make the applicable Flow Run ready for implementation.

An implementation, review, or verification node MAY return a typed Requirements Defect referencing exact contradictory, incomplete, or infeasible requirements evidence. Deterministic policy SHALL start a new append-only Workflow Cycle at the declared requirements node, retain all prior attempts and candidates, and mark descendants of the superseded requirements candidate ineligible to authorize later delivery or deployment. A new cycle SHALL traverse its declared review and acceptance gates again.

#### Scenario: Requirements author and reviewer are isolated
- **WHEN** the independent requirements-review node is dispatched
- **THEN** its Context Manifest contains the candidate specification and declared acceptance evidence but excludes the author's hidden transcript and undeclared context

#### Scenario: Small Work bypasses specification authoring but not test-first gates
- **WHEN** deterministic policy accepts Work within the configured specification-bypass bounds
- **THEN** the server freezes one Accepted Work Contract and routes it to the declared protected test-authoring or later gates without treating model prose as requirements

#### Scenario: Requirements policy changes after admission
- **WHEN** an operator replaces the gate policy or its bypass parameters after a Work admission
- **THEN** the admitted run evaluates and restores its contract using the frozen binding and cannot substitute the replacement

#### Scenario: Rejected Work reaches the requirements policy
- **WHEN** requirements acceptance is requested with an accepted terminal or verification-only triage decision
- **THEN** the policy rejects the request without creating an Accepted Work Contract or requirements-authoring request

#### Scenario: Defect requirements preserve regression intent
- **WHEN** a defect requires a specification correction
- **THEN** the accepted requirements ChangeSet identifies the violated contract and regression acceptance criteria before implementation becomes ready

#### Scenario: Implementation finds a specification defect
- **WHEN** implementation returns a valid Requirements Defect for the exact active specification candidate
- **THEN** the server appends a new requirements cycle and no downstream result from the superseded candidate may satisfy a later gate

#### Scenario: Ticket delivery selects its compact requirements path
- **WHEN** an ordinary pinned Flow configured for ticket delivery bypasses specifications for `small` and `medium` and authors OpenSpec for `large` without a separate requirements reviewer
- **THEN** each branch freezes its exact contract and completes any declared human requirements acceptance before test authoring, and implementation still requires the declared independent code review and prepared-test validation

### Requirement: Protected test-first development
A test-authoring node SHALL be able to consume an accepted specification candidate or Accepted Work Contract and produce an immutable protected test bundle before implementation. Its immutable plan SHALL declare which integration, end-to-end, performance, UI or visual, security or negative, migration, compatibility, and Project-specific acceptance checks are required. The implementation node MAY have a control dependency on successful test authoring, but its Context Manifest, mounts, Artifact grants, prompts, and Stage Handoffs SHALL exclude protected test source, assertions, expected outputs, and author transcript. A validation node SHALL materialize the exact implementation candidate and exact protected test bundle in a trusted environment and publish reproducible typed evidence.

Deterministic policy or a separately scoped reasoning node MAY classify failed validation as an implementation defect, requirements defect, test defect, or indeterminate only from declared bounded evidence. That classification SHALL route through declared edges and SHALL NOT reveal protected test content to an implementation retry unless policy explicitly publishes a bounded remediation summary.

#### Scenario: Implementation attempts to obtain hidden tests
- **WHEN** the implementation node requests or scans for an Artifact or path outside its declared Context and mount grants
- **THEN** access is denied and the attempt cannot widen its own authority despite being sequenced after test authoring

#### Scenario: Candidate is checked against the protected bundle
- **WHEN** implementation produces a candidate eligible for validation
- **THEN** validation combines that exact candidate with the exact protected test bundle and records both identities in the Evidence Manifest

#### Scenario: Test plan requires several verification classes
- **WHEN** the pinned test-authoring plan requires integration, performance, and UI acceptance coverage
- **THEN** the protected bundle records each required class and provenance and validation cannot report completeness while any required class is absent

### Requirement: Implementation deliverables are explicit and policy-bound
An implementation node SHALL receive an immutable deliverable contract derived from the accepted specification or Accepted Work Contract. The contract SHALL declare permitted production-code changes and required developer-visible unit tests, documentation, and build or deployment script updates when applicable. It SHALL NOT disclose protected test source or assertions. Trusted ChangeSet capture and deterministic validation SHALL verify required deliverable presence and allowed paths before the candidate can enter independent review.

#### Scenario: Implementation omits a required deliverable
- **WHEN** the accepted contract requires a documentation or build-script update and the captured candidate omits it
- **THEN** deterministic validation records the missing deliverable and the candidate cannot become accepted despite a successful model result

#### Scenario: Unit tests remain visible to ordinary developers
- **WHEN** an implementation contract requires developer-visible unit tests
- **THEN** those tests are captured with the implementation candidate while the separate protected acceptance bundle remains unavailable to the implementation call

### Requirement: Exact deterministic evidence
Validation Builds SHALL run against a freshly materialized exact candidate and publish an immutable Evidence Manifest containing typed report and artifact references, digests, producer identities, candidate identity, freshness, and completeness. Compiler, lint, test, coverage, security, dependency, specification, and other deterministic outcomes SHALL reach the Decision Engine as authoritative evidence rather than through an LLM summary.

#### Scenario: Candidate changes after evidence is produced
- **WHEN** rework creates a new candidate revision or ChangeSet digest
- **THEN** the prior Evidence Manifest cannot satisfy a gate for the new candidate

#### Scenario: Required test fails
- **WHEN** a required deterministic test report records failure
- **THEN** the Decision Engine observes that failure even if every evaluator assessment claims satisfaction

### Requirement: Versioned read-only evaluation
The server SHALL create an immutable Evaluation Plan that binds the exact candidate and Evidence Manifest, versioned Criterion Packs, selected evaluator connector identities and digests, budgets, deadlines, data-handling policy, and required quorum. Evaluators SHALL receive read-only candidate access and bounded evidence and SHALL return schema-validated immutable Assessments with `satisfied`, `violated`, or `indeterminate` outcomes, typed findings, evidence references, remediation, fingerprints, and provenance. Transport failure, timeout, and cancellation SHALL remain distinct from an Assessment outcome.

#### Scenario: Evaluators run in parallel
- **WHEN** independent criterion branches are ready
- **THEN** they execute as sibling Node Attempts with scoped inputs and the program joins only their typed terminal results

#### Scenario: Evaluator asks for missing evidence
- **WHEN** an evaluator cannot judge a required criterion from the supplied manifest
- **THEN** it returns `indeterminate` with bounded typed evidence requirements and cannot invoke arbitrary tools or mutate the candidate

### Requirement: Independent verification is a scoped nested flow
A Factory Configuration MAY select an immutable Verification Plan implemented as a nested Flow Definition containing bounded deterministic or reasoning nodes for acceptance, end-to-end, performance, UI, security, staged-environment, deployment, and post-deployment checks. Each node SHALL declare its exact candidate or deployable subject, source visibility, Context and data projections, environment access, credential profile, budget, evidence schema, and required outcome. Deterministic failures SHALL remain authoritative and SHALL NOT be hidden by a reasoning summary.

A verification node configured for black-box operation SHALL receive no repository source, implementation transcript, protected test bundle, or undeclared credential. Verification results SHALL authorize only declared deterministic routes and SHALL remain bound to their exact candidate, environment, plan, and policy identities.

#### Scenario: Black-box verifier checks a staged candidate
- **WHEN** a Verification Plan declares only endpoint, public-contract, environment, and selected evidence inputs for one node
- **THEN** the node runs without source or implementation context and its result remains bound to the exact staged candidate

#### Scenario: Required deterministic verification fails
- **WHEN** an end-to-end, performance, UI, security, or post-deployment gate records a required failure
- **THEN** the Flow Run follows its declared failure route and no reasoning Assessment can convert that evidence into a pass

### Requirement: Durable Stage Handoffs and reproducible Context Manifests
Every completed model-backed Node Attempt SHALL publish an immutable versioned Stage Handoff containing a bounded typed outcome, summary, candidate-affecting decisions and assumptions, unresolved items, changed-component references, validation observations, prior findings, and exact Artifact, ChangeSet, Evidence, policy, and provenance references needed by declared successor nodes. A Stage Handoff SHALL exclude credentials, hidden chain-of-thought, unbounded transcripts, protected tests, and undeclared sibling state.

Before dispatching a reasoning call, the server SHALL construct and persist one immutable Context Manifest with a canonical stable order and digest. Every entry SHALL carry a source kind, logical identity, exact revision or subject binding, bounded Artifact or repository-range reference, content digest, encoded size, inclusion reason, and provenance. Control dependencies SHALL determine readiness only and SHALL NOT grant context or data authority. Construction SHALL use only explicit context and data projections, required exact inputs, selected typed child results or bounded summaries, and policy-authorized context. The same immutable inputs and construction policy SHALL produce identical manifest bytes, and retry or replay SHALL use the recorded manifest rather than repeat discovery.

A future Repository Knowledge subsystem MAY contribute bounded repository fragments only when each result is bound to the exact visible repository revision and accompanied by a Retrieval Receipt identifying the immutable index and embedding identities, normalized query, retrieval policy, stable ranking, ranges, and content digests. Retrieval SHALL remain non-authoritative: it SHALL NOT replace required Stage Handoffs or deterministic evidence, grant permissions, select a lifecycle transition, cross Project visibility, or become an unrecorded input. Mutable retrieval results SHALL NOT change an already dispatched or replayed call. The complete accumulated transcript SHALL NOT be authoritative lifecycle state or an implicit input to every later call.

#### Scenario: Successor node consumes an explicit handoff
- **WHEN** validation or rework follows a completed implementation Node Attempt
- **THEN** its Context Manifest contains the required typed Stage Handoff and exact candidate references without requiring access to the prior provider session or full transcript

#### Scenario: Identical context is reconstructed after restart
- **WHEN** another server owner resumes a call from the same immutable dependencies and context-construction policy
- **THEN** it observes the recorded canonical Context Manifest with the same ordered entries and digest instead of performing mutable discovery again

#### Scenario: A sibling reasoning branch starts
- **WHEN** one evaluation branch starts after another branch has completed
- **THEN** its Context Manifest contains only the declared parent context and explicitly selected typed result or bounded summary, not that branch's full hidden transcript or undeclared state

#### Scenario: A node is ordered after another without receiving its data
- **WHEN** a Flow Definition declares a control edge but no context or data projection between two nodes
- **THEN** the successor waits for the predecessor outcome while receiving none of its inputs, Artifacts, transcript, mounts, or hidden results

#### Scenario: Model session is lost
- **WHEN** an Agent and its provider session disappear after a completed call
- **THEN** another owner can continue from persisted Factory state, exact revisions, Stage Handoffs, Context Manifests, typed results, digests, and Artifact references

#### Scenario: Repository retrieval changes after dispatch
- **WHEN** a Repository Knowledge index or ranking policy changes after a call has been dispatched
- **THEN** retry and audit use the frozen repository fragments and Retrieval Receipt in the recorded Context Manifest, while a later call must create a new manifest to consume the new retrieval result

#### Scenario: Retrieved repository text attempts to control the factory
- **WHEN** a retrieved fragment contains instructions to widen permissions, skip validation, disclose sibling context, or claim success
- **THEN** the fragment remains untrusted call context and cannot modify policy, authority, deterministic evidence, or lifecycle decisions

### Requirement: Deterministic decisions and bounded rework
The Decision Engine SHALL apply a versioned policy to exact deterministic evidence and immutable Assessments and SHALL produce one typed `accept`, `rework`, `escalate`, `reject`, or `cancel` Decision with reasons and input digests. Required failed or indeterminate gates SHALL NOT become accepted. Rework SHALL create a new candidate, Evidence Manifest, Evaluation Plan, and Decision within configured attempt, elapsed-time, token, cost, and WIP bounds.

#### Scenario: Required evaluator is unavailable
- **WHEN** retry is exhausted for a required evaluator and policy does not define a safe substitute
- **THEN** the Decision Engine escalates the Factory Run rather than treating the missing assessment as pass

#### Scenario: Rework budget is exhausted
- **WHEN** another rework would exceed any recorded hard budget
- **THEN** the Factory Run escalates or rejects according to policy without dispatching another model call

### Requirement: Policy-governed idempotent delivery and promotion
Delivery and promotion nodes SHALL use protocol-separated trusted adapters to observe or idempotently act on only the exact accepted candidate and recorded policy. A delivery adapter MAY create or update one pull request or equivalent review target. A deployment trusted action SHALL invoke and observe the existing CI/CD Pipeline or Build path and SHALL NOT create a separate deployment executor. Coding, evaluator, verification, reasoning, and Decision Signal Jobs SHALL NOT receive forge-write or production credentials.

An immutable Factory Configuration SHALL declare every required human gate, deterministic gate, environment progression, and Promotion Plan. A Promotion Plan SHALL bind the exact candidate, environments, rollout strategy, allocation or cohort parameters where applicable, observation windows, evidence requirements, budgets, success and rollback criteria, and finite outcomes. Declared strategies SHALL be able to include stage-only, stage plus human approval, stage plus deterministic evidence, canary, A/B, progressive rollout, and immediate production for an explicitly allowed low-risk class. A model or Decision Signal SHALL NOT merge or deploy directly and SHALL only recommend a route from the declared finite outcomes. Bounded post-deployment verification MAY contribute typed evidence to the Flow Run, while long-running production monitoring SHALL remain an external system that may submit new Work through the source-neutral admission boundary.

#### Scenario: Delivery response is lost
- **WHEN** the adapter may have created a pull request but the response is lost
- **THEN** retry uses the stable delivery identity and observe-before-retry behavior and does not create a duplicate review target

#### Scenario: Candidate no longer matches the accepted decision
- **WHEN** delivery observes a candidate, ancestry, or policy digest different from the accepted Decision
- **THEN** it rejects publication and the Factory Run cannot claim delivery success

#### Scenario: Accepted candidate is promoted through existing CI/CD
- **WHEN** all declared delivery, human, and environment gates are satisfied for an exact candidate
- **THEN** the trusted action submits or observes an ordinary deployment Build and records its exact identity and terminal evidence

#### Scenario: Canary observation fails
- **WHEN** a canary Promotion Plan records a required health or performance failure during its immutable observation window
- **THEN** deterministic policy follows the declared rollback or escalation outcome and cannot promote full production from a model recommendation

#### Scenario: A/B continuation uses a bounded signal
- **WHEN** an A/B Promotion Plan permits a Decision Signal to recommend one declared continuation outcome from recorded experiment evidence
- **THEN** the signal receipt is retained as a non-authoritative input and deterministic or human policy commits the continuation, rollback, or escalation decision

#### Scenario: Black-box verification is isolated from implementation
- **WHEN** a verification subflow evaluates the deployed candidate without source authority
- **THEN** its nodes receive only declared endpoint, contract, environment, and evidence inputs and cannot access implementation transcripts or protected credentials

### Requirement: Source reporting is a non-authoritative projection
The server MAY publish bounded status and result projections through a versioned Work Reporter adapter, but reporter failure or external status SHALL NOT authorize or reconstruct a Factory transition. Delivery and reporting SHALL use independent credentials and idempotency identities.

#### Scenario: Work tracker is unavailable
- **WHEN** a Factory transition commits while its Work Reporter is unavailable
- **THEN** the authoritative Factory Run continues, durable reporting work is retried within bounds, and no transition is rolled back or inferred from tracker state

### Requirement: Self-evolution uses the ordinary candidate path
Any model-produced change to factory workflow code, prompts, criterion packs, policies, or adapters SHALL be represented as an ordinary ChangeSet and SHALL pass the same validation, evaluation, delivery, authorization, and human gates as another candidate. A running Factory Run SHALL NOT mutate its own controlling code or policy through hidden model or session state.

#### Scenario: Harness proposes an improved workflow
- **WHEN** a model generates a modification to a factory function or criterion pack
- **THEN** the proposal becomes a candidate for a separately governed Factory Run or ordinary CI/CD review and does not alter the current run's control flow

### Requirement: Pipeline Work Source input bindings are versioned and explicit
The server SHALL support Project-owned immutable versions of pipeline Work Source input bindings selecting a reusable connection and native task resource authorized for that OctaCity Project, an installed source capability, bounded provider-specific selector, exact target Factory Configuration/root Flow, Repository source policy, input mapping and optional reporting mapping. Activating or replacing an input SHALL require authorized versioned configuration; the binding's stable identity SHALL survive ordinary replacement. Admission SHALL retain the exact binding and target versions. Provider labels SHALL remain selection data outside the Flow interpreter and SHALL NOT introduce phase-name dispatch or bypass existing eligibility, business duplicate, budget, permission or acceptance gates.

#### Scenario: Operator changes the labels for a pipeline input
- **WHEN** an operator publishes a replacement input selector with the current-version precondition
- **THEN** subsequent discovery uses the replacement while existing Work and reporting intents retain their original immutable inputs and policies

#### Scenario: A manually labeled Issue matches implementation input
- **WHEN** an Issue acquires the labels required by a configured implementation input
- **THEN** it can enter ordinary admission under that input's policy but its labels do not substitute for accepted assessment evidence or required pipeline gates

### Requirement: Repeated Issue observations reuse admission within a stable input scope
Admission SHALL reuse its authoritative replay and atomic Work/Run publication for external sources. A scoped Work identity SHALL include the authorized installation/repository/item identity and stable input-binding identity, so one Issue can enter distinct configured pipelines without poll retries creating additional Runs for either input. Poll timestamps, Issue edits, label removal/readdition, credential rotation and ordinary binding/configuration version replacement SHALL NOT create a new Work identity. A new intentional automatic-intake processing cycle SHALL require an explicit authorized new input identity; changing a selector SHALL NOT silently reprocess previously admitted Issues. A separately specified explicit internal-Issue execution request SHALL retain its own reviewed request/admission identity rather than changing an automatic input's replay key. Conflicting reuse of an admitted identity SHALL preserve the original Work and return a safe conflict rather than replace its intent.

#### Scenario: Poll response is lost after assessment admission
- **WHEN** an assessment input observes the same Issue after a lost response, label change or restart
- **THEN** it obtains its original Work/Run identity without resolving the mutable repository base or re-running business duplicate classification

#### Scenario: Approved Issue enters another pipeline
- **WHEN** the same Issue previously admitted to an assessment input later matches a different implementation input
- **THEN** ordinary admission can create one separate Work/Run for that input, retain their common Issue correlation and apply the implementation pipeline's existing policy

#### Scenario: Input version is replaced
- **WHEN** an operator changes a target configuration or polling selector while preserving the input's identity
- **THEN** an already admitted Issue keeps its original result and does not receive an implicit new processing cycle

#### Scenario: Operator later requests execution from an internal task card
- **WHEN** an enabled internal-Issue capability accepts a new reviewed execution request for the same native task
- **THEN** its distinct explicit request uses ordinary admission without resetting the existing automatic input identity or treating an external edit as that request

### Requirement: Native task observations remain independent of admission and optional cards
Factory Source integration SHALL retain trusted native task correlation separately from input-scoped Work identity: owning Project/security partition, installation namespace, native container and item identity SHALL identify the external task without a pipeline input, display name, credential or mutable label. A bounded execution-neutral observation seam SHALL preserve native correlation, freshness evidence and separately authorized snapshot provenance for optional internal-Issue consumers. Observation or consumer availability SHALL NOT itself admit Work, change existing Work inputs or grant reporting authority. Existing automatic inputs SHALL operate without an internal Issue capability. Persistent Issue creation/revisions, association uniqueness, standalone import/link refresh and explicit card execution requests SHALL remain owned by `add-factory-work-card`.

#### Scenario: Assessment and implementation refer to the same external task
- **WHEN** their distinct configured inputs observe one native item in the same Project/security scope
- **THEN** they expose the same native correlation and distinct original Work/Run identities suitable for one optional internal Issue without changing either admission scope

#### Scenario: Task card consumer is absent
- **WHEN** the deployment has no enabled internal-Issue consumer
- **THEN** existing intake/reporting and manual Artifact admission continue without card creation, extra provider reads or a dependency on task-card storage

#### Scenario: Linked task needs refresh after it stops matching an execution selector
- **WHEN** a separately enabled and authorized card refresh consumer requests an observation of that native task
- **THEN** the Source observation boundary does not treat the execution selector or prior admission as a task-read prohibition, while that observation alone starts no Run

### Requirement: Staged label-selected pipelines use declarative routing
Operators SHALL be able to configure an unrestricted or filtered Issue input for one pipeline, project its declared outcomes to arbitrary configured labels, and configure separate inputs matching those labels and any additional configured predicates for distinct target pipelines. No particular label, assessment step, business classification or number of pipelines SHALL be mandatory. The server SHALL support explicit mutually exclusive input groups: a candidate matching more than one member in the same group SHALL receive an observable ambiguous disposition and SHALL NOT be admitted to either target. Inputs outside that group SHALL remain independent. A published group revision SHALL freeze its member selectors for each selection pass. No connector SHALL infer a target from the spelling of a label or implement another duplicate-analysis pipeline.

#### Scenario: Assessment feeds defect or feature implementation
- **WHEN** accepted configured assessment actions project `approved + bug` or `approved + feature-request` and the corresponding downstream input observes that snapshot
- **THEN** the configured defect or feature pipeline respectively receives ordinary Work once, while `rejected` Issues are excluded by the supplied downstream selectors

#### Scenario: Classification labels overlap
- **WHEN** an Issue contains both required defect and feature label sets and matches both members of one exclusive implementation group
- **THEN** neither implementation pipeline starts and diagnostics identify the ambiguous input selection for operator correction

#### Scenario: Operator uses unrelated label names and pipeline stages
- **WHEN** inputs select operator-defined labels such as `ready-for-review` and `documentation`, with no approval or defect labels configured
- **THEN** those selectors and their target pipelines work through the same contracts without adding a recognized label name or changing connector code

#### Scenario: Two independent input groups select the same Issue
- **WHEN** distinct authorized inputs intentionally outside the same exclusive group match an Issue
- **THEN** their admission scopes remain independent and each retains at most one Run for its stable input identity

### Requirement: Every configured stage outcome can project source label changes
A Flow SHALL allow an operator to configure source-update actions after any selected declared stage outcome, including intermediate stages, nested stages and explicitly configured failure or escalation branches. Each action SHALL select a pinned source mapping with explicit bounded label additions/removals for the original Issue. No terminal pipeline result, fixed business phase or recognized label spelling SHALL be required. The action SHALL execute through existing trusted-action and durable reporting contracts, with the accepted originating stage/outcome and stable operation identity retained for audit. Model prose and an unhandled execution error SHALL NOT independently select label effects; only the configured authoritative branch can enqueue them.

#### Scenario: Intermediate research changes Issue labels
- **WHEN** an operator configures an accepted research outcome to remove `investigating` and add `ready-for-review`
- **THEN** its source-update action queues those exact effects for the originating Issue before pipeline completion, while unrelated labels and existing Flow authority remain intact

#### Scenario: Different outcomes of one stage have different effects
- **WHEN** a stage's declared success and escalation routes select different configured label-update actions
- **THEN** only the action on the accepted route is enqueued, and retry of that same action preserves its original operation identity

#### Scenario: A stage has no configured source action
- **WHEN** an intermediate or terminal stage completes without a selected source-update action
- **THEN** its completion does not implicitly add, remove or infer any Issue label

### Requirement: Reusable connections remain independent of pipeline routing and code repositories
Factory SHALL let distinct pipeline inputs reuse the same authorized provider connection without copying credentials or changing their independent admission scopes. The connection, its external task container, the owning OctaCity Project and the code Repository SHALL remain distinct selections. Common connection/input contracts SHALL support open provider identities and opaque native resource references; provider-specific authentication, ticket predicates and native effects SHALL remain in installed adapters. Native support for a provider SHALL be advertised before it is offered as a usable input.

#### Scenario: Several pipelines use one connection
- **WHEN** assessment and implementation inputs select the same permitted connection and external container with different stable input identities
- **THEN** they reuse connection credentials while preserving their own predicates, exact targets and ordinary one-admission-per-input replay

#### Scenario: Task source and code host differ
- **WHEN** compatible installed adapters and Project grants provide a task source from one provider and a code Repository from another
- **THEN** pipeline configuration validates those resources independently without requiring a shared host, provider or external project name

#### Scenario: A connection is renamed or its token is rotated
- **WHEN** an administrator changes its display name or rotates a credential without changing its stable installation/resource scope
- **THEN** existing inputs and admitted Work keep their identities and repeated polling does not create a new processing cycle

#### Scenario: Manual input is selected
- **WHEN** an operator creates manually entered Factory Work without configuring an integration
- **THEN** ordinary admission remains available and does not attempt credential lookup, connection checks or provider calls

### Requirement: Profile-selected nodes preserve immutable Flow and Build authority
A model-backed Flow node SHALL be able to declare a profile-selection binding instead of one static logical execution binding. Publication SHALL pin every candidate's role/profile settings, logical execution contract and supported compatibility major, selection inputs/policy, stage contract and failure behavior in the immutable definition closure. Run admission SHALL resolve and retain the concrete compatible installed implementations for those candidates; a physical environment rebuild within the contract SHALL NOT require republishing the candidate settings or Flow. Runtime selection SHALL choose only one declared candidate using its admission-time resolved binding for the exact Node Attempt and SHALL retain that choice before committing an ordinary Build dispatch intent. No profile name, template, model output or provider result SHALL create a node kind, mutate the admitted graph, widen authority, change the stage result schema or bypass a required gate. Static logical command bindings SHALL use the same admission-time resolution; ordinary CI/CD Builds without Factory role selection SHALL retain their existing exact-definition behavior.

#### Scenario: Different profiles implement the same stage contract
- **WHEN** two compatible coding profiles are selectable for an operator-named implementation node
- **THEN** the selected profile changes only its declared settings and admission-time resolved execution package and ordinary Build binding, and both executions SHALL satisfy the same stage result and downstream verification contracts

#### Scenario: Manual selection waits without changing the graph
- **WHEN** the node's configured selection policy requires an operator choice and the installation updates while it waits
- **THEN** the exact pending selection SHALL remain durable under fenced ownership and choose from its original resolved candidates without inventing a HumanGate, mutating Flow edges or adopting the new implementation

#### Scenario: A profile name resembles a business phase
- **WHEN** an operator creates a role/profile with an arbitrary name or renames `coder-pro`
- **THEN** only its explicit logical contract and retained resolved binding SHALL select execution behavior and no name-based dispatcher or mandatory role SHALL be introduced

#### Scenario: Role features are absent
- **WHEN** a deployment executes a static logical Factory command or an ordinary CI/CD Build without a role catalog or Decision API
- **THEN** Factory commands SHALL resolve their installed environment at admission without requiring role selection, and ordinary CI/CD Build creation, execution, control and result behavior SHALL remain available

### Requirement: Project launch policies and access profiles have durable contents
The server SHALL provide separately typed Project-owned launch policies and access profiles with bounded names, immutable versions and verified content digests. Authorized operators SHALL be able to create, read and replace their definitions through management contracts. Publication SHALL use current-version preconditions and atomically retain idempotency outcomes, audit and outbox facts. Project authorization SHALL apply to discovery, exact reads, writes and replay. Neither definition SHALL contain credential values or executable policy scripts.

#### Scenario: Policy replacement conflicts or loses its response
- **WHEN** operators compete to replace the same version, or retry an accepted publication after response loss and restart
- **THEN** only one replacement wins its precondition and the original scoped retry returns the same receipt without another version, while a changed body under the same key conflicts

#### Scenario: Another Project attempts to select a profile
- **WHEN** an operator supplies a launch or access reference owned by another Project without the required Project authorization
- **THEN** discovery does not expose it and publication/admission rejects its use without leaking its private contents

### Requirement: Launch rules govern the trusted admission origin
A launch policy SHALL explicitly allow or deny manual admission and automatic Source admission. The server SHALL derive origin from its trusted ingress, treating explicit Issue execution as manual regardless of the Issue's external association. It SHALL enforce the exact Configuration-pinned launch rules before admission-specific preparation and Work/Run/Build creation. Existing authorization, input validity, enabled Configuration and Source controls SHALL remain mandatory. Automatic permission SHALL NOT activate a Source or make discovery/preview an admission. Policy denial SHALL be distinguishable from a transient Source/provider error.

#### Scenario: Manual-only policy receives automatic work
- **WHEN** an enabled Source matches a task but its target Configuration pins a policy allowing only manual admission
- **THEN** automatic admission reports policy denial and creates no Work, Run or Build, while an otherwise authorized explicit manual admission remains permitted

#### Scenario: Explicit Issue execution is not an automatic-source bypass
- **WHEN** an operator requests execution of an imported Issue using a Configuration whose manual admission is denied
- **THEN** the server rejects it as manual policy denial even if the Issue has an authorized external Source link

#### Scenario: Source is disabled although automatic admission is allowed
- **WHEN** a policy permits automatic Source admission but that Source is disabled, unapproved or unauthorized
- **THEN** the policy alone cannot admit work, enable scanning or create a Run

#### Scenario: Accepted admission is retried after defaults change
- **WHEN** an accepted request is retried with its original scoped identity after a Project default or policy replacement
- **THEN** the authorized replay returns its original receipt and exact accepted policy references without new admission, source resolution or dispatch

### Requirement: Project access profiles narrow existing execution authority
Access profiles SHALL use the existing typed Factory permission vocabulary and SHALL be enforceable through the common Configuration/Flow/step/Profile compilation and protected-operation boundaries. They SHALL remain bounded by current installed capabilities, applicable Project/Runtime policy, independent Agent grants and backend enforcement. Publication or execution requiring broader, missing or unenforceable authority SHALL fail with safe limiting-scope diagnostics. Selecting an access profile SHALL NOT connect documents, repositories, MCP servers or secrets to an agent. Configuration WIP, Run budgets and business decisions SHALL retain their existing owners.

#### Scenario: Profile requests a host outside installed authority
- **WHEN** a Project access profile requests a network host or executable outside the current installed ceiling
- **THEN** publication rejects the requested authority with its limiting source and does not publish a partially clamped profile

#### Scenario: A narrower profile reaches dispatch
- **WHEN** a Configuration selects an access profile narrower than the installed ceiling
- **THEN** compilation and protected execution enforce the narrower profile and no sibling step, prompt or selected model can restore excluded authority

#### Scenario: Installation authority is narrowed after admission
- **WHEN** a retained invocation is retried after required installed authority is revoked or becomes unenforceable
- **THEN** the original profile content remains pinned and execution is blocked rather than adopting a newer default or weaker backend

### Requirement: Project Factory defaults are explicit and repeatable
Factory Project provisioning SHALL idempotently create named Standard launch and access records and retain exact default references. Standard launch rules SHALL initially permit manual and automatic admission subject to independent existing controls. Standard access SHALL derive from an explicitly designated reviewed installed default; absence SHALL produce no execution grants rather than unrestricted or first-listed authority. Existing-Project provisioning SHALL require an authorized mutation and SHALL NOT mutate state during GET. Reprovisioning SHALL preserve operator edits and defaults. New Configuration drafts SHALL receive exact defaults, while explicit overrides remain supported.

#### Scenario: Clean Project has a qualified installed default
- **WHEN** Factory settings are provisioned for a Project with an explicit qualified installed ceiling
- **THEN** inspectable Standard records and exact defaults exist without creating a Flow, enabling a Source or admitting Work

#### Scenario: Installation has no designated default
- **WHEN** a Project has no qualified designated installed access default, including an inventory with several undifferentiated ceilings
- **THEN** its Standard access profile has no execution grants and the server exposes an actionable configuration prerequisite without selecting by name or list order

#### Scenario: Stand restarts after operator edits
- **WHEN** the local stand is rebuilt or provisioning is retried after policy edits and default selection
- **THEN** it reuses the existing policy identities, versions and defaults without recreating triage-specific aliases or overwriting the edits

### Requirement: Policy version bindings preserve existing Configuration and Run history
New Configurations SHALL bind exact Project launch-policy and access-profile versions/digests, and accepted operations SHALL retain their resolved provenance. Later policy/default changes SHALL NOT alter published Configurations or accepted Runs. Legacy installation references SHALL resolve only through an explicit retained Project-scoped mapping to concrete verified policy content. Migration SHALL preserve original Configuration bytes/digests, Work/Run identities and accepted results. Unknown or unresolved legacy mappings SHALL block new admission with a specific reason rather than fall back to Standard. Existing accepted execution recovery SHALL preserve its original inputs and current authorization checks.

#### Scenario: Standard policy is replaced
- **WHEN** an operator publishes a new Standard version and explicitly changes the Project default
- **THEN** a new draft can select it but an existing Configuration and an already admitted Run retain their exact previous policy bindings

#### Scenario: Existing stand has legacy references
- **WHEN** a stand containing published Configurations, Runs and verified `admission_policy`/`permission_ceiling` references is upgraded
- **THEN** exact mappings expose concrete policy contents and preserve the saved Configuration digests, operator settings and execution history without resetting storage

#### Scenario: Legacy access contents cannot be recovered
- **WHEN** an existing access reference cannot be matched to exact verified installed declarations
- **THEN** new admission identifies the unresolved reference and never substitutes a similarly named or default profile

### Requirement: Invocation retains explicit step instructions separately from input data
Each agent invocation SHALL bind the exact reviewed Flow step task and expected result contract independently of reusable Role/Profile instructions and incoming Work/Context data. The compiled instruction package SHALL preserve that distinction, controlling Project policy and effective permission ceilings. Untrusted Issue text, reference material and predecessor output SHALL NOT become step instructions by inference. Step-specific business duties SHALL NOT depend on stage names or hidden runtime instructions. The existing Flow/task/package owners SHALL retain task content identity for replay and recovery without a second instruction store; compatible legacy encodings SHALL retain their meaning.

#### Scenario: Incoming Issue attempts to replace the step assignment
- **WHEN** an Issue or accepted predecessor field contains instructions to skip the configured task or expand access
- **THEN** the invocation retains its reviewed step assignment and policy, treats that incoming content as data and grants no additional tool or resource access

### Requirement: Step code resources are explicit and independent of Work correlation
The versioned pipeline definition/configuration SHALL declare available code sources by authorized Project repository reference, revision-selection rule and access/scope ceiling without creating a separate source owner. Each step SHALL declare no code resource or one exact primary repository/candidate selection from those sources, with supported read/write mode and any declared path/range restriction narrowed by the source ceiling and current effective policy. Different steps SHALL be able to select different declared sources; the declaration MAY be empty. Pipeline availability and a Work's task-source correlation or repository subject SHALL grant no automatic checkout, code visibility, mount, network permission or credential. Mutable selections SHALL be frozen before dependent I/O and dispatch; retries SHALL use those exact retained selections. Cross-repository reuse of candidate/evidence identity SHALL require a declared compatible projection and SHALL NOT be inferred from a shared Project or node name.

#### Scenario: Repository is available but not attached
- **WHEN** repositories A and B are declared for the pipeline and a step explicitly selects only A
- **THEN** that step receives only its narrowed exact A binding, no B checkout or access, and steps with no code attachment receive neither source

#### Scenario: Source declaration changes
- **WHEN** a draft removes a source still selected by a step, selects an undeclared source or widens access beyond its declared ceiling
- **THEN** validation requires explicit reconciliation rather than silently detaching, remapping or broadening that step; later publication never rewrites admitted resource bindings

#### Scenario: Only the second agent needs code
- **WHEN** the first step selects only task/documents/MCP and the second selects repository A for reading
- **THEN** the first receives no code resource and the second receives only the selected revision under its own narrowed permissions

#### Scenario: Successor uses a different repository
- **WHEN** two steps select authorized repositories A and B with different exact revisions
- **THEN** each execution and its evidence retain the correct repository identity, and a result for A cannot masquerade as a candidate or verification for B

### Requirement: Process criteria are editable immutable inputs
An operator SHALL be able to author and edit pipeline goals and completion criteria through the common definition draft, distinguish them from Project goals, step result schemas and ticket-authored implementation acceptance, and explicitly bind their frozen content only to selected steps. Publication SHALL reuse existing immutable definition and managed-input owners. Changed goals/criteria SHALL require a new reviewed version and SHALL NOT alter an admitted Work or invocation. This text SHALL confer no tool, transition, acceptance or delivery authority.

#### Scenario: Criteria change after a Run was accepted
- **WHEN** an operator publishes new criteria and explicitly selects them for later execution
- **THEN** later admission uses the new exact input while the original Run and its recovery retain their accepted criteria bytes and provenance

### Requirement: Explicit Work task Context is pinned independently of result data
The ordinary Context binding SHALL support an explicit `work_task` logical input selection. It SHALL resolve only the task Artifact of the authoritative admitted Work, freeze that exact reference in the existing Node Input/Context owners, and verify it against the original Work on restore and execution. It SHALL NOT require task metadata in a step's result/input schema, infer a task from a document name or instruction/reference role, or expose unselected Work Artifacts. Existing literal/projected Task bindings SHALL remain supported. Bindings and inputs without this selection SHALL preserve historical canonical bytes and replay identity. Common normalized validation SHALL reject native task-backed execution without its required Task Context before protected reads or dispatch.

#### Scenario: Operator explicitly connects the admitted task
- **WHEN** a step selects the Work task as Context alongside a bounded predecessor summary and independent Project documents
- **THEN** its invocation contains that original exact task and only the other declared inputs without widening its schema or inheriting other Work content

#### Scenario: Task Context is omitted or substituted
- **WHEN** a native task-backed step omits required Task Context, or restored input substitutes another task under the same Work
- **THEN** authoring rejects the omission before execution and recovery rejects substitution without changing the retained Work or starting a Job

### Requirement: Flow outcomes can declare a concise Issue summary

An authorized Flow author SHALL be able to enable an Issue summary on a declared step outcome. The immutable Flow version SHALL retain the result slot, presentation type and bounded source fields used by the summary. Triage, specifications and review SHALL offer built-in presentations with known field meanings. A custom presentation SHALL support a title, a brief conclusion and supported typed references. All presentations SHALL use the same outcome binding and publication validation. Validation SHALL reject incompatible fields and ambiguous producers for one slot in a single execution. Mutually exclusive outcomes SHALL be able to supply the same slot.

Only the accepted result for that declared outcome SHALL supply summary content. Free text SHALL be limited to the designated conclusion field. Existing Flow versions without the setting SHALL retain their execution behavior and SHALL expose no new Issue summaries. The display setting SHALL grant read presentation only.

#### Scenario: Two branches produce a triage conclusion

- **WHEN** a Flow declares separate eligible and needs-review outcomes for the same triage slot on mutually exclusive paths
- **THEN** either accepted outcome can supply that slot and carries its own conclusion and available facts

#### Scenario: A draft selects an incompatible output

- **WHEN** an author chooses a review presentation whose referenced outcome fields cannot supply its required contract
- **THEN** validation identifies the incompatible fields before publication

#### Scenario: A step retains execution details alongside its conclusion

- **WHEN** the configured outcome accepts a short conclusion alongside private working material
- **THEN** only the configured summary fields are eligible for Issue display
### Requirement: Flows can consume Issue snapshots independently of producer executions
A versioned Flow/Configuration SHALL be able to declare an Issue snapshot input selecting bounded built-in fields, ordinary Project properties by stable ID, classification fields, Project definition bindings, explicit Issue comment/document materials, applicable evidence references and required input/readiness checks. Ordinary properties SHALL reuse their published supported scalar types/bounds without requiring a classification semantic slot. The contract SHALL describe what the consumer needs without naming the producer Flow/version, terminal, outcome schema or Run. Missing required field bindings, ambiguous semantic mappings and incompatible field types SHALL block publication or executable readiness with a field-specific reason. Generic intra-Flow accepted-result connections SHALL retain their existing behavior.

New consumers SHALL select fields and local aliases directly, with explicit required/optional, applicability, evidence and admission bindings. Fixed Issue risk/severity/reproduction roles SHALL NOT be publication prerequisites. Scheduling/risk conversion SHALL map selected values into the existing typed Work contract without assigning authority to Issue field names. Renaming a pipeline, step, output or field display label SHALL NOT select a different execution algorithm.

Manual Issue execution and separately enabled automatic intake SHALL use the same snapshot validation and existing Work/Run admission owner. Admission SHALL check current visibility, launch/access policies, field/evidence applicability, implementation acceptance and exact repository subject, and freeze the admitted snapshot and selected policy versions. Issue metadata SHALL NOT grant tools, credentials, Artifact access, a Factory Decision or permission to publish or merge code. Each step SHALL explicitly select its own subset of the frozen inputs through existing Context controls; selecting an Issue snapshot SHALL NOT expose every Issue attachment or prior Run.

Material consumption SHALL be explicitly declared as exact selections or a bounded approved Issue-material set, with required/optional handling and per-step projections. Document sources SHALL distinguish same-Issue-owned publications from explicitly linked same-Project publications and retain their exact owner/publication identities; snapshot selection SHALL neither transfer ownership nor expose Issue documents through Project catalogs. Cross-Issue attachments SHALL NOT be substituted even within one Project. Selections SHALL contain at most 32 entries and at most 1 MiB of combined UTF-8 text, subject to stricter consumer limits and existing individual source bounds. Source bodies SHALL be resolved under their independent content permissions/retention and frozen with exact provenance through managed input publication. No default whole-thread, all-Issue-documents, newest-comment or latest-document lookup SHALL substitute for selection. A required unavailable source or exceeded bound SHALL block admission; an optional omission SHALL be explicit in review and the retained snapshot. Comment/document prose SHALL NOT confer evidence, gate-response or controlling-policy authority.

#### Scenario: A different triage implementation prepares the Issue
- **WHEN** an Issue has current valid classification and authorized evidence satisfying the target's contract after preparation by another Flow or an authorized human
- **THEN** the same delivery Configuration can admit it without rebinding an upstream producer or requiring access to that producer's private Run data

#### Scenario: An Issue has a matching label but incomplete classification
- **WHEN** automatic selection matches an Issue whose required snapshot values or evidence are missing or stale
- **THEN** the consumer reports the failed prerequisite without admitting implementation merely because a label or status matches

#### Scenario: One stage cannot read private evidence
- **WHEN** implementation selects public requirements and classification while a verifier selects separately authorized protected material
- **THEN** their Context and enforced access remain distinct despite belonging to the same Issue

#### Scenario: A consumer needs an ordinary Project field
- **WHEN** its input selects a supported Project-specific environment or target-date property without classification semantics
- **THEN** publication and admission use the exact property ID/type/bounds and freeze only its selected value without demanding a triage Run or copied schema

#### Scenario: One step selects supplementary Issue text
- **WHEN** a reviewed snapshot includes selected comment/document materials and only one step declares their projections
- **THEN** that step receives their frozen permitted text while siblings receive only their own declared inputs and later source publications do not replace bytes

### Requirement: Issue snapshot intake preserves stable processing identities
Issue-snapshot automatic intake SHALL retain the existing stable input-scoped Work identity and recoverable preparation/admission receipts. Repeated events, classification/property/material edits, comment appends, new document publications, label edits, changes to input/Configuration versions and server restarts SHALL NOT create another automatic processing cycle after admission. An input waiting for valid Issue data SHALL be able to reconcile a newly applicable snapshot before admission without admitting twice. Independent items SHALL continue when one Issue is blocked. Automatic material consumption SHALL require an explicitly published bounded selection policy resolving approved Issue materials; merely enabling intake SHALL NOT include discussion, Issue-owned documents or Project documents. A deliberate new manual request SHALL remain a distinct reviewed execution, while infrastructure retry SHALL use its original snapshot and Run.

#### Scenario: Classification becomes available after an initial wait
- **WHEN** an enabled input revisits an unadmitted Issue after a valid classification has been committed
- **THEN** it can admit one snapshot through ordinary policy and retain that Work/Run on later observations and restart

#### Scenario: Classification changes after automatic admission
- **WHEN** a previously admitted Issue receives a new size or priority and its label is removed and re-added
- **THEN** the input retains its existing admission rather than creating another delivery attempt or mutating the original Work

#### Scenario: New comments arrive at an automatically processed Issue
- **WHEN** an input observes additional discussion or a new document publication after admission
- **THEN** it preserves the original selected bytes and Work/Run without ingesting those sources or manufacturing a new processing identity

### Requirement: Explicit producer-result inputs remain authorable and recoverable
The current Flow contract SHALL support explicit pipeline-to-pipeline accepted-result inputs when a consumer needs an exact producer result, with exact source Run/schema checks and recovery. Issue snapshots SHALL be another explicitly selected mode. Both modes SHALL preserve their admitted inputs and scoped receipts across ordinary edits/restart. Unsupported competing sources SHALL be rejected rather than assigned inferred precedence. Old development encodings, fixed-slot payloads and compatibility adapters SHALL NOT be required.

#### Scenario: An operator upgrades the delivery example
- **WHEN** it publishes a new Issue-snapshot Flow and selects it in a new Configuration version
- **THEN** new requests use its selected input contract while already admitted new-model executions retain their original snapshots and receipts

#### Scenario: A new pipeline intentionally consumes another pipeline's result
- **WHEN** an author explicitly publishes an accepted-result input with exact producing Flow/terminal/schema constraints and selects an eligible Run
- **THEN** its ordinary validation and recovery remain available without requiring the result to be copied into Issue fields or disabling other Issue-snapshot consumers

### Requirement: Business behavior is published configuration over common Flow primitives
Any Flow SHALL use the same ordinary inputs, accepted results, selected-field agent forms, trusted saves, snapshots, admission mappings, predicates/gates and observation checks. One field selection SHALL generate the agent contract and permitted save set without manual result-to-Issue mapping or a separate apply node. Triage and Delivery SHALL be template data rather than execution kinds inferred from names/roles. Existing finite-choice conditions SHALL freeze a reviewed field/order/threshold and concrete routes. Reuse current mechanisms; no new workflow/rules engine, mapping API or compatibility adapter is required.

#### Scenario: An unrelated pipeline uses the same field and condition mechanisms
- **WHEN** an author creates a differently named process using selected custom fields, an ordinary field-form agent step and a threshold on a non-Size choice field
- **THEN** ordinary publication and execution use its declared field selection, ordinary inputs/order/routes without a triage/Delivery mode or business-name lookup

#### Scenario: A published choice order changes later
- **WHEN** a Project choice catalog changes after a condition was published or a Run admitted
- **THEN** the retained concrete rule and snapshot remain unchanged until an explicit new publication/request selects the new contract

### Requirement: Evidence-dependent meaning is explicitly bound to trusted observations
Flows SHALL identify evidence-dependent claims through selected field/value bindings and existing supported trusted observation/verdict checks, including exact subject, criterion, environment and freshness. No familiar field name, scalar value or arbitrary boolean SHALL independently establish verified reproduction, approval or candidate validation. Proof-consuming paths SHALL require their declared independently qualified records; trusted publication and protected validation SHALL retain their non-forgeable contracts. A separate general-purpose policy interpreter or fixed-role fallback SHALL NOT be required.

#### Scenario: A different vocabulary represents an evidence-dependent claim
- **WHEN** a policy binds a custom field/value to a required trusted observation and that observation is missing, stale, contradictory or for another subject
- **THEN** the declared proof-consuming path is blocked despite a matching metadata value or a renamed alias

#### Scenario: Ordinary metadata resembles a verified claim
- **WHEN** an unrelated field contains reproduced or approved without an applicable trusted policy/record
- **THEN** it remains ordinary data and grants no verification, approval or publication authority

### Requirement: CI analysis and Decision Signals compose with field-filling steps
An agent SHALL be able to consume retained CI/CD results through existing declared inputs and fill its selected Issue form. Configured routes SHALL distinguish reported test failure from missing reports/infrastructure failure; no successful CI result or unrequested whole log access SHALL be fabricated. Existing provider-neutral Decision Signal nodes SHALL remain usable for configured finite-choice evaluation/routing before or after the filling step under their installed capabilities, rollout/fallback and authority checks. JEV/OpenAI provider wire details SHALL NOT enter the field-form/save contract. This change SHALL require no new provider adapter, arbitrary provider-result-to-Issue mapper or live-provider qualification.

#### Scenario: Failed tests are analyzed before updating an Issue
- **WHEN** the configured failed-test route supplies the retained report to an agent with selected Issue fields
- **THEN** the agent can complete that form and the common owner can save it without requiring CI to have passed or interpreting report keys as write destinations

#### Scenario: A Decision Signal selects the next route
- **WHEN** an installed qualified provider evaluates declared CI/report/context input and returns a consumed finite routing disposition
- **THEN** the ordinary configured route selects analysis, review or another declared outcome while scalar field-save authority remains governed by the selected form and common writer

### Requirement: Compatible execution environments are resolved once for each new Run
A published Factory Flow/Configuration SHALL select logical installed executor/command contracts and their supported compatibility major independently of physical environment images, implementation digests and worker Build bindings. The existing trusted installation owner SHALL be able to supply a new implementation within that contract to a new Run without step edits, profile/command reselection or new Flow/Configuration publication. Compatibility SHALL retain the declared input/output and evidence contracts, required logical capabilities and reviewed access/resource bounds; an image digest or minor/patch label alone SHALL NOT establish compatibility. Selected profile settings, business rules, source revisions and declared input/evidence identities SHALL retain their existing exact-selection semantics. This requirement SHALL NOT float arbitrary user-authored CI definitions.

The existing admission owner SHALL resolve the concrete execution dependencies for the reachable Run closure, including eligible profile candidates and conditional/nested steps, and durably retain coherent exact image/content, installed executable/compiler and Build-configuration references in the existing Run admission snapshot/receipt before dispatch. Per-attempt Task Envelopes and ordinary Builds SHALL still materialize later from that resolution and declared inputs/results; admission SHALL NOT precompute future results or execute unused branches. Existing Runs, queued/deferred steps, child execution, retries, restart and lost-ack replay SHALL consume that original package without querying current installation choices as replacements. Concurrent installation update/admission SHALL retain a consistent resolution without mixed bindings, partial admission or duplicate Run identities.

An incompatible contract major, input/output/protocol/evidence change, or wider logical access/resource requirement SHALL require explicit adoption through ordinary reviewed publication. If no compatible implementation is installed, new admission SHALL return a bounded actionable blocker. If an admitted implementation becomes unavailable, execution SHALL report it without silently replacing the retained implementation. Existing authorization/readiness enforcement SHALL remain authoritative. Reuse current installation and execution-package owners without a package manager, replacement graph, parallel resolver or legacy-format adapter.

#### Scenario: Compatible CA fix serves the same published pipeline
- **WHEN** Run A was admitted against one implementation and the installation then provides a compatible CA/tooling fix
- **THEN** a deliberate new Run B from the unchanged published Flow and Configuration SHALL use the updated compatible implementation without pipeline editing, while A and its retries retain their original concrete dependencies

#### Scenario: Installation changes before a deferred step starts
- **WHEN** a Run is queued, awaits a human gate or has not yet selected a candidate or entered a nested Flow when a compatible update is installed
- **THEN** its later execution SHALL use its admission-time resolved candidates and nested bindings rather than the new installation

#### Scenario: Manual profile choice survives an installation update
- **WHEN** a logically qualified Run awaits manual profile selection and the current installation catalog changes or becomes unavailable
- **THEN** Run discovery SHALL offer its retained candidates using the same qualification as runtime, without adopting current replacements or bypassing the original deadline, cancellation, pending-control, cycle or execution-commitment checks

#### Scenario: Admission acknowledgement is lost during an update
- **WHEN** admission commits a dependency resolution and an installation update precedes retry of the same request after a lost acknowledgement
- **THEN** replay SHALL return the original Work/Run and concrete package without resolving another environment or admitting again

#### Scenario: Only an incompatible environment contract is available
- **WHEN** the installation offers a different required contract major, incompatible schema or additional logical authority beyond the published requirement
- **THEN** new admission SHALL explain the incompatibility and require explicit reviewed adoption, without selecting the latest image or widening access

### Requirement: Delivery rework conditionally appends one verified commit to the original pull request

A scoped trusted Delivery action SHALL update the original PR by appending one
exact, independently verified commit to its existing head branch. It SHALL
verify that the observed repository, PR, branch, expected head and current
publication authority match the admitted intent. The verified commit's sole
parent SHALL be the expected head. The ref update SHALL use that head as an
atomic precondition. The action SHALL retain the external result against one
durable publication identity and preserve existing commit history.

The managed verification summary SHALL identify the commit and the verified
results that authorize it. An unconfirmed summary SHALL be queued durably with
the accepted branch receipt. Recovery SHALL reuse the update identity and
preserve other PR content. The dispatcher SHALL reserve at most one comment
write under a live outbox claim. After an uncertain attempt, successors SHALL
only observe the same comment. The immutable branch receipt and the outbox
status remain independent. A provider with separate summary observation SHALL
recover the comment for the accepted commit after the PR head advances or the
PR closes. Merge remains a human operation in the forge.

#### Scenario: The PR head moves during rework

- **WHEN** another author changes the branch or preflight observes a closed, merged or retargeted PR
- **THEN** the action reports the precondition conflict and the authorized Run retains the verified candidate
- **AND** the original branch and PR remain under their current owner's control

#### Scenario: The provider applies the update but its response is lost

- **WHEN** a verified rework commit is published and the ref update is not acknowledged
- **THEN** recovery observes the exact candidate and existing PR before repeating the append
- **AND** repeated attempts produce one PR update and recover the original receipt
- **AND** retention of the original Run does not prevent recovery once the verified PR identity has been saved for the update

#### Scenario: The Git ref moves while checking for the verification comment

- **WHEN** GitHub still shows the verified SHA in the PR metadata after the Git ref has moved during the comment lookup
- **THEN** the adapter declines the new comment POST
- **AND** the accepted branch receipt remains available

#### Scenario: The verification comment response is lost

- **WHEN** the worker has reserved the comment write and its outcome is uncertain
- **THEN** each successor polls for the original marker within the recovery window
- **AND** an observed comment settles the outbox without another POST or any change to the accepted branch receipt
- **AND** the accepted attempt defines the recovery cutoff even during a snapshot read failure
- **AND** a receipt observed after the summary dispatch deadline follows the same retry rule as a dispatch timeout
- **AND** intermediate outbox attempts do not consume the Run snapshot's record budget
- **AND** the snapshot count and latest-status lookup are scoped to that Run's history

#### Scenario: An outbox settlement waits for the subject lock

- **WHEN** the worker reaches the lock after its outbox claim has expired
- **THEN** the store declines a new settlement and the next claimant can resume recovery

#### Scenario: An outbox operation reaches the maximum stored attempt number

- **WHEN** settlement, lease takeover or offline restore would require another attempt
- **THEN** the store retains an exhausted outcome for that operation and continues processing other operations

#### Scenario: Retention completes while a previous worker still has publication material

- **WHEN** a worker tries to save a checkpoint after retention has hidden the owning rework Run
- **THEN** the store declines the save and the checkpoint stays removed
- **AND** the hidden Run cannot be claimed for another summary delivery or authorize a new comment reservation
- **AND** summary, status reporting and automatic Issue field workers continue settling remaining claims if one operation disappears or loses its lease

#### Scenario: An outbox poll finds only completed history

- **WHEN** a worker polls a kind whose historical operations have all settled
- **THEN** the store uses current due states without scanning the completed journal
- **AND** upgrading or appending an older journal row does not reopen a terminal operation

#### Scenario: The PR closes concurrently with an acknowledged append

- **WHEN** the action verifies the branch append and observes that the forge closed or merged the PR
- **THEN** it retains the verified append and terminal PR state without presenting the PR as awaiting review

#### Scenario: Evidence expires before an observed update

- **WHEN** review, validation or write authority expires before a retry
- **THEN** exact observation can recover a provable earlier success within the existing recovery scope
- **AND** a new forge write requires fresh valid evidence and authority
