# REST Control Plane Specification

## Purpose

Defines the stable REST adapter through which trusted-network operators and automation manage OctaCity without coupling application commands and queries to HTTP or requiring a graphical user interface.

## Requirements

### Requirement: Versioned machine-readable REST interface
The server SHALL expose its initial management interface below `/api/v1`, use bounded JSON request and response bodies, return stable machine-readable error codes, and publish an OpenAPI document matching the running implementation.

#### Scenario: Client discovers the contract
- **WHEN** a client requests the OpenAPI document
- **THEN** the server returns the operations, schemas, deployment security mode, and error responses implemented by that release

#### Scenario: Unsupported input is rejected
- **WHEN** a request has an unsupported media type, unknown command field, oversized body, or unsupported API version
- **THEN** the server rejects it without changing durable state and returns a stable error code

### Requirement: Unauthenticated trusted-network management
The first release SHALL accept management requests without operator authentication, authorization scopes, or role evaluation. The management listener SHALL expose this security mode explicitly through configuration and operational metadata and SHALL remain separate from authenticated agent and webhook routes.

#### Scenario: Management request reaches the trusted listener
- **WHEN** a syntactically valid management command reaches the configured trusted-network listener
- **THEN** the server evaluates the command without requiring an operator credential and audits it as an unauthenticated management actor

### Requirement: Transport-independent management authorization
Every management command and query SHALL carry a bounded normalized management actor and SHALL be authorized against a stable action and resource description before its application handler can observe the request. Authorization SHALL remain outside REST DTOs and infrastructure adapters. The trusted-network release SHALL use an explicit policy that authorizes its unauthenticated management actor for every currently registered management action without claiming an authenticated identity.

#### Scenario: Trusted-network request is authorized
- **WHEN** a valid request reaches the trusted-network management listener
- **THEN** the server normalizes an unauthenticated management actor, authorizes the action and resource through the management policy, and dispatches the existing application operation

#### Scenario: Another management transport invokes the same operation
- **WHEN** a future non-REST management adapter submits the same typed command or query with an equivalent actor context
- **THEN** it crosses the same authorization decision instead of duplicating policy in the transport adapter

### Requirement: Authorization denial is side-effect free
An authorization denial SHALL return a stable forbidden outcome before invoking the application operation, opening an authoritative mutation transaction, resolving a private transfer capability, or exposing whether a protected resource exists. The denial response SHALL retain the safe request correlation identity and SHALL NOT expose policy internals, credentials, actor attributes, or protected resource metadata.

#### Scenario: Management action is denied
- **WHEN** the configured management policy denies an actor's requested action and resource
- **THEN** the server returns the stable forbidden response and no command, query, audit mutation fact, outbox entry, or idempotency outcome is created by the protected operation

### Requirement: Idempotent commands and concurrency control
Every mutating REST command SHALL accept an idempotency key, return the same logical result for an exact replay by the same management security scope, reject reuse with different content, prevent one actor scope from receiving another actor scope's replayed outcome, and use an entity version or equivalent precondition where concurrent updates could conflict.

#### Scenario: Lost command response is retried
- **WHEN** a client repeats an identical command with the same idempotency key and management security scope after losing the response
- **THEN** the server returns the original result without applying the mutation twice

#### Scenario: Idempotency key is reused across actor scopes
- **WHEN** another management actor scope submits a command using the same caller-selected idempotency key
- **THEN** the server does not disclose or replay the first scope's stored outcome and evaluates the second request in its own idempotency scope

#### Scenario: Concurrent update is stale
- **WHEN** a client updates a resource using an obsolete version precondition
- **THEN** the server returns a conflict and preserves the newer state

### Requirement: Bounded collection and event reads
Collection endpoints SHALL provide deterministic cursor pagination. Job-event reads SHALL support a bounded wait after a caller-supplied sequence cursor so command-line clients can follow live execution without WebSocket state.

#### Scenario: Follow job events
- **WHEN** a client requests events after the last observed sequence with a bounded wait
- **THEN** the server returns the next contiguous page when available or an empty page with a current cursor when the wait expires

### Requirement: Authorization-safe collection reads
Collection, search, and event reads SHALL apply an authorization-derived visibility scope before deterministic ordering, pagination, counts, freshness calculation, snippets, or cursor creation. The server SHALL NOT fetch an unrestricted page and remove unauthorized rows afterward.

#### Scenario: Actor can observe only part of a collection
- **WHEN** a management policy restricts an actor to a subset of otherwise matching resources
- **THEN** every returned item, page boundary, cursor, count, and freshness value is derived only from that authorized subset

#### Scenario: Actor has no visible resources
- **WHEN** an actor is authorized to perform the collection action but its visibility scope is empty
- **THEN** the server returns a valid empty page without disclosing whether hidden resources exist

### Requirement: Inter-Build Trigger management
The management REST API SHALL expose typed commands and queries to create, inspect, list, and publish replacement versions of source-scoped internal Build-completion Triggers. Requests SHALL identify exact upstream and downstream Build Configuration versions, one terminal outcome, an explicit downstream source strategy, bounded constant parameters, priority, and enabled state. The API SHALL NOT require callers to submit an untyped provider payload or use a time-based schedule to represent an inter-Build dependency.

#### Scenario: Operator creates a success dependency
- **WHEN** a trusted-network client creates an enabled internal Trigger from Build Configuration A success to Build Configuration B with a valid source strategy
- **THEN** the API returns a versioned logical Trigger resource whose exact replay is idempotent

#### Scenario: Operator selects incompatible revision inheritance
- **WHEN** the source and target configurations do not use a compatible Repository identity
- **THEN** the API rejects inherited-revision selection with a stable validation error and creates no Trigger version

#### Scenario: Operator disables a dependency
- **WHEN** a client publishes a disabled replacement version using the current version precondition
- **THEN** later upstream terminal events do not create downstream Builds while already accepted occurrences remain immutable

### Requirement: Bounded build-log search
The REST API SHALL provide backend-neutral search over redacted committed build logs. A request SHALL use a bounded UTF-8 query, select full-text terms or literal-fragment mode, and MAY filter by project, Build, Attempt, Job, stream, and time range. Responses SHALL use deterministic cursor pagination and return bounded context snippets, logical chunk and event-sequence references, and index freshness without exposing object-store locations or database-specific query syntax. Unbounded regular-expression search SHALL NOT be part of the initial API.

#### Scenario: Client searches for an error across a Build
- **WHEN** a client submits a bounded full-text query scoped to one Build
- **THEN** the server returns matching redacted snippets with Job, stream and sequence context in a deterministic page

#### Scenario: Client searches for a path or error code
- **WHEN** a client submits a bounded literal-fragment query scoped to a project or Build
- **THEN** the server can match the exact fragment without requiring the client to understand PostgreSQL tokenization

#### Scenario: Search projection is behind durable logs
- **WHEN** committed log chunks have not yet been indexed
- **THEN** the response exposes contiguous indexed-through and authoritative committed-through positions so an empty result cannot be mistaken for a fully caught-up search

### Requirement: Build Result retention management
The management REST API SHALL expose the recorded automatic-retention deadlines and active hold state for a Build Result and SHALL provide idempotent commands to place and release a permanent or time-bounded Build Result hold. A place command SHALL require a bounded reason and MAY specify an expiry. Hold responses SHALL expose logical state and available audit identity without storage-provider details or credentials.

#### Scenario: Automation pins a Build Result
- **WHEN** a trusted-network client submits a valid hold command with an idempotency key before retention begins
- **THEN** the API returns the active hold and an exact replay returns the same logical result

#### Scenario: Automation unpins a Build Result
- **WHEN** a trusted-network client releases the active hold with the required concurrency precondition
- **THEN** the API returns the resulting retention state and does not reset any automatic-retention deadline

#### Scenario: Automation pins a result after deletion begins
- **WHEN** a trusted-network client attempts to place a hold after the Build Result has become retention-invisible
- **THEN** the API returns a stable conflict and does not claim that deleted or partially deleted data is protected

### Requirement: REST-only initial product surface
Every operation required to manage project hierarchies, pipelines, build configurations, triggers, builds, attempts, jobs, agent pools, agents, outputs, repository integrations, Factory Configurations, Work admission, Factory Runs, stage attempts, candidates, evidence, evaluations, decisions, escalations, delivery-for-review, follow and search build logs, diagnose execution, drain capacity, and maintain the server SHALL be available through REST; no CI/CD or Dark Factory workflow SHALL require a Web UI.

#### Scenario: Headless operation
- **WHEN** an operator uses only an HTTP client and the published OpenAPI contract
- **THEN** the operator can complete the documented server and agent lifecycle

#### Scenario: Headless CI/CD operation
- **WHEN** an operator uses only an HTTP client and the published OpenAPI contract without configuring Factory mode
- **THEN** the operator can complete the documented server, Agent, and ordinary Build lifecycle unchanged

#### Scenario: Headless Factory operation
- **WHEN** an operator uses only an HTTP client and the published OpenAPI contract for an enabled Factory Configuration
- **THEN** the operator can admit Work, inspect and control its Factory Run, resolve escalation, request delivery for review, and correlate every action to Builds and audit evidence

### Requirement: Expandable Project navigation summaries
The management REST API SHALL report on each Project collection summary whether the Project has at least one visible direct child. Child existence SHALL be derived with the same authorization visibility as the returned collection and SHALL NOT require a client to probe every Project independently. The existing Project detail representation SHALL remain compatible.

#### Scenario: Visible Project has a visible direct child
- **WHEN** a client lists a Project whose direct child is visible to the caller
- **THEN** that Project summary reports that it can be expanded

#### Scenario: Project has no visible direct child
- **WHEN** a Project has no direct children or all of its direct children are hidden from the caller
- **THEN** that Project summary reports that it cannot be expanded without revealing hidden descendants

### Requirement: Project-owned definition discovery
The management REST API SHALL expose authorization-safe, project-scoped, cursor-paginated collections of the current Pipeline, Repository, Build Configuration, and Trigger definition versions. Collection items SHALL contain the stable identity, owning Project identity, current version, operator-facing name or kind, relevant enabled state, and publication time needed to select the exact version through an existing detail endpoint. Trigger discovery SHALL distinguish manual, scheduled, and internal definitions without exposing provider credentials or webhook secrets.

#### Scenario: Client discovers current Project definitions
- **WHEN** a client lists one supported definition collection for a visible Project
- **THEN** the server returns a bounded deterministic page of current visible summaries and an exclusive continuation cursor when another page exists

#### Scenario: Definition has several immutable versions
- **WHEN** a Project-owned definition has multiple published versions
- **THEN** its discovery collection contains only the current version while the existing version-addressed endpoint remains available for exact historical reads

#### Scenario: Project has no definitions of one kind
- **WHEN** the requested Project is visible but has no visible current definitions in that collection
- **THEN** the server returns a valid empty page without requiring a known definition identity

### Requirement: Project Build discovery
The management REST API SHALL expose an authorization-safe, project-scoped, cursor-paginated Build collection ordered deterministically from newest to oldest. A client SHALL be able to filter the collection by exact Build Configuration identity and Build state. Each summary SHALL identify the Build, owning Project, selected Build Configuration and version, creation cause and time, current Attempt identity, number and state, and terminal time or outcome when available without embedding the complete Attempt DAG or event history.

#### Scenario: Client lists recent Project Builds
- **WHEN** a client requests the first bounded Build page for a visible Project
- **THEN** the server returns the newest visible summaries in deterministic order and a cursor that continues strictly after the last returned Build

#### Scenario: Client filters by configuration and state
- **WHEN** a client supplies a valid Build Configuration identity and Build state belonging to the selected Project
- **THEN** every returned summary matches both filters and pagination is computed over only the matching visible Builds

#### Scenario: Hidden Builds surround a page boundary
- **WHEN** non-visible Builds sort before, within, or after the requested page
- **THEN** returned items, ordering, page size, and continuation cursor are derived only from visible matching Builds

#### Scenario: Existing client reads one Build
- **WHEN** a client continues to use the existing Build detail endpoint
- **THEN** its request and representation remain compatible and do not require use of the discovery collection

### Requirement: Agent capacity discovery
The management REST API SHALL expose authorization-safe, cursor-paginated Agent and Agent Pool collections for the capacity explorer. The Agent collection SHALL accept an optional exact Agent Pool identity and SHALL apply that filter before ordering, pagination, and cursor production. Because every enrolled Agent belongs to exactly one current Agent Pool, the API SHALL NOT invent an unassigned-Agent state. The API SHALL expose the current Agent Pool representation by stable Pool identity in addition to the existing immutable version-addressed read. An Agent detail representation SHALL include an optional bounded, non-secret projection of its current execution sufficient to identify the active Build, Attempt, Job, and lease state without exposing fencing material or requiring the console to reconstruct coordinator state. These reads SHALL publish capacity and execution facts, not a client-facing scheduling-compatibility decision.

#### Scenario: Client expands one Agent Pool
- **WHEN** a client lists Agents with a visible Agent Pool identity
- **THEN** the server returns only visible Agents currently assigned to that Pool in deterministic cursor order

#### Scenario: Client opens the current Agent Pool
- **WHEN** a client requests a visible Agent Pool by stable identity without a version
- **THEN** the server returns its current immutable version while the existing version-addressed endpoint remains available for exact historical reads

#### Scenario: Agent has a current execution
- **WHEN** a visible Agent owns a current non-terminal lease
- **THEN** its detail representation contains the safe Build, Attempt, Job, and lease-state projection and no credential, bearer, or fencing token

#### Scenario: Agent is idle
- **WHEN** a visible Agent has no current non-terminal lease
- **THEN** its detail representation reports no current execution rather than fabricating an unassigned or compatible-capacity state

#### Scenario: Capacity cannot satisfy a workload
- **WHEN** published Agent or Pool capacity facts differ from a workload's requirements
- **THEN** the API returns the authoritative facts without publishing a derived scheduling decision for the console to reproduce

### Requirement: Bounded operator resource search
The management REST API SHALL expose an authorization-safe, cursor-paginated resource search for Projects, Builds, Agents, and Agent Pools. Search SHALL accept a bounded normalized query, an optional bounded set of resource kinds, a bounded page size, and an exclusive cursor bound to the normalized query and kinds. Results SHALL be typed and SHALL contain only the stable identity, safe operator-facing label, resource kind, and bounded non-secret context needed to distinguish and open the corresponding existing detail resource. Matching SHALL cover stable identifiers and the operator-facing Project, Build Configuration, Agent, and Agent Pool names available to the search projection. Exact identifier matches SHALL rank before normalized name-prefix matches and other normalized name matches, with resource kind, normalized label, and stable identity providing deterministic tie ordering. Authorization visibility SHALL be applied before ranking, pagination, and cursor production.

#### Scenario: Client searches across resource kinds
- **WHEN** a client submits a valid query without restricting resource kinds
- **THEN** the server returns one bounded page of typed visible Project, Build, Agent, and Agent Pool matches in deterministic rank order and an exclusive continuation cursor when more matches exist

#### Scenario: Client restricts search kinds
- **WHEN** a client searches only Builds or only Agents and Agent Pools
- **THEN** every result belongs to one requested kind and pagination is computed only over visible matching resources of those kinds

#### Scenario: Hidden matches surround a search page boundary
- **WHEN** non-visible resources would otherwise rank before, within, or after the requested search page
- **THEN** returned results, ordering, page size, and continuation cursor are derived only from visible matches

#### Scenario: Search cursor belongs to another query
- **WHEN** a client reuses a cursor with different normalized query text or resource kinds
- **THEN** the server rejects the cursor as invalid rather than skipping or disclosing results from the previous search

#### Scenario: Search query is absent or outside bounds
- **WHEN** a client submits an empty query or a query outside the declared normalized length bound
- **THEN** the server rejects it with the stable validation response and does not perform an unbounded collection scan

### Requirement: Bounded operator attention feed
The management REST API SHALL expose an authorization-safe, newest-first, cursor-paginated attention feed for attention-worthy Build, Agent, and Agent Pool transitions selected by a bounded target-identity set and for server-classified critical system conditions explicitly requested by the client. Each item SHALL have a stable attention identity, typed category, severity, safe code and summary, occurrence time, optional resolution time, and optional visible resource target sufficient to open an existing detail endpoint. The feed SHALL NOT model a recipient, personal unread state, arbitrary audit history, raw Job events, or ordinary unrelated successes. Target selection SHALL NOT grant visibility, and authorization SHALL be applied before classification, ordering, pagination, and cursor production. Cursors SHALL bind the target set, critical-condition selection, and time bounds.

#### Scenario: Client requests attention for favorite resources
- **WHEN** a client submits a bounded set of Build, Agent, and Agent Pool identities from its local favorites
- **THEN** the server returns only visible attention-worthy transitions for those targets in deterministic newest-first order without treating the submitted identities as authorization

#### Scenario: Client requests critical system conditions
- **WHEN** a client explicitly includes critical system conditions
- **THEN** the server returns visible active or recently changed critical conditions with their server-classified severity and resolution state

#### Scenario: Server readiness changes
- **WHEN** the readiness monitor observes a required dependency become unavailable or time out and later recover
- **THEN** the server durably opens one idempotent safe critical condition for that runtime source and classified failure and resolves only that source's condition after recovery

#### Scenario: Client supplies no attention scope
- **WHEN** a client supplies neither target identities nor critical-condition selection
- **THEN** the server rejects the request instead of returning an unbounded general activity stream

#### Scenario: Hidden target appears in the requested set
- **WHEN** the requested target set contains a resource the caller cannot observe
- **THEN** no item or cursor reveals whether that target exists and visible items retain correct page bounds

#### Scenario: Client reuses a cursor with another scope
- **WHEN** a client changes the target set, critical-condition selection, or time bounds while reusing a cursor
- **THEN** the server rejects the cursor as invalid rather than continuing the previous attention stream

### Requirement: Versioned Factory Configuration management
The management REST API SHALL expose typed authorization-safe commands and queries to create, inspect, list, validate, and publish replacement Factory Configuration versions owned by a Project. It SHALL expose bounded authorization-filtered choice collections for selectable Build Configurations, execution policies and targets, permission profiles and semantic enforcement capabilities, Decision Signal adapters, exact models, question kinds and profile policies, criterion packs, evaluator connectors, secret and workload-identity profile references, delivery adapters, and other logical references needed by a management client. Requests SHALL use bounded structured admission, stage, Build Configuration, budget, WIP, permission, optional Decision Signal routing and tool-risk rollout, evaluation, rework, and delivery policy; SHALL reject unknown provider payloads; SHALL require idempotency and current-version preconditions for mutations; and SHALL expose logical adapter and policy identities without credentials.

#### Scenario: Operator creates a Factory Configuration
- **WHEN** an authorized client submits a valid configuration using visible Project, Build Configuration, criterion-pack, connector, and policy identities
- **THEN** the API returns one immutable version and an exact replay returns the same logical result

#### Scenario: Management client discovers configuration choices
- **WHEN** an authorized client prepares a Factory Configuration for a visible Project
- **THEN** bounded choice collections contain only references selectable under current Project and deployment policy plus safe capability and compatibility metadata, without credentials, hidden resources, or manually constructed provider payloads

#### Scenario: Client validates before publication
- **WHEN** a client submits a bounded configuration candidate for validation without publishing it
- **THEN** the API returns normalized field-level errors, effective permission narrowing, required Agent and backend capabilities, unavailable references, and safe warnings without allocating a configuration version or accepting a lifecycle mutation

#### Scenario: Configuration contains unavailable authority
- **WHEN** a request names a permission, secret profile, execution target, connector, or delivery operation unavailable under the Project and deployment policy
- **THEN** the API returns a stable validation or conflict response and publishes no usable configuration version

#### Scenario: Client selects a Decision Signal provider
- **WHEN** a client configures JEV or another compatible decision-model adapter for routing or tool risk
- **THEN** it selects a server-published exact adapter/model/profile choice with supported capabilities, purpose-specific rollout mode, thresholds, fallback and policy version rather than posting provider credentials or an arbitrary wire payload

#### Scenario: Mutable model alias is selected
- **WHEN** a client selects a supported provider alias while preparing a configuration
- **THEN** authoritative validation resolves and displays the exact model identity that publication will freeze, or rejects publication when exact resolution is unavailable

### Requirement: Bounded Work admission commands
The management REST API SHALL accept a manual provider-neutral Work Submission containing a visible Factory Configuration, scoped external identity, explicit repository-backed or repository-free subject, task and process-completion/acceptance inputs, optional specification references, bounded priority and risk, and bounded metadata. Repository-backed inputs SHALL retain an allowed base reference; repository-free inputs SHALL require no synthetic Repository. Step resources SHALL be explicit exact references in the reviewed configuration or supported admitted selections. The command SHALL use an idempotency key and return the existing logical admission result for an exact scoped replay before resolving mutable source state again. Legacy repository-backed requests and replay identities SHALL retain their meaning.

#### Scenario: Manual Work is admitted
- **WHEN** an authorized client submits valid Work to an enabled Factory Configuration
- **THEN** the API returns immutable Work/Run identities, the exact selected subject/resources or explicit source absence, current state and safe request correlation without source or model credentials

#### Scenario: Manual Work replay changes content
- **WHEN** a client reuses an admission idempotency identity with a different subject, task, base reference, criteria, selected resources or configuration
- **THEN** the API rejects the mismatch and neither mutates the existing Factory Run nor creates another one

### Requirement: Authorization-safe Factory Run discovery
The management REST API SHALL expose project-scoped and global authorization-safe Factory Run collections with deterministic newest-first cursor pagination and bounded filters for Factory Configuration, source kind, lifecycle state, decision, delivery state, and time. A summary SHALL expose safe Work identity, Project, configuration version, exact base and current candidate identities when available, current stage and attempt, state, budget status, latest decision, escalation and delivery summaries, and timestamps without embedding full traces, raw task content, findings, credentials, or private provider links.

#### Scenario: Client lists active Factory Runs
- **WHEN** a client requests a bounded page filtered to visible non-terminal runs
- **THEN** ordering, filters, counts, and continuation cursor are computed over only authorized matching runs

#### Scenario: Hidden runs surround a page boundary
- **WHEN** non-visible Factory Runs sort before, within, or after the requested page
- **THEN** returned items and cursor reveal nothing about hidden runs and retain deterministic page bounds

### Requirement: Factory Run diagnostics
The management REST API SHALL expose one Factory Run and bounded cursor-paginated views of its immutable Work Envelope summary, Stage Attempts, linked Builds, Task Envelope metadata, Decision Signal Requests and Receipts, ChangeSets, Evidence Manifests, Evaluation Plans, Assessments, Decisions, budget consumption, escalations, delivery attempts, reporter status, and audit correlation. Responses SHALL use logical identities and safe digest/provenance metadata and SHALL NOT expose raw hidden reasoning, unredacted prompts or command text, raw provider payloads, secrets, permanent object locations, or provider and forge credentials.

#### Scenario: Client diagnoses a rework decision
- **WHEN** a visible Factory Run has produced a rework Decision
- **THEN** the API links the exact candidate, deterministic failures, required Assessments, policy reasons, prior Stage Attempt, and next bounded action without requiring the client to infer control flow

#### Scenario: Evaluation branch is still active
- **WHEN** some required evaluator Stage Attempts are terminal and another remains active
- **THEN** the response distinguishes branch states and the pending deterministic join without claiming a final Decision

#### Scenario: Client diagnoses a signal-influenced route
- **WHEN** bounded control consumed a routing or tool-risk Decision Signal
- **THEN** the API distinguishes the non-authoritative typed signal and confidence semantics from the deterministic policy disposition and links their exact provider, model, question-set, input and policy digests

### Requirement: Idempotent Factory control commands
The management REST API SHALL expose typed idempotent commands to cancel a non-terminal Factory Run, retry an eligible infrastructure-failed Stage Attempt, acknowledge or resolve an escalation with a bounded disposition, and request delivery for review of the exact currently accepted candidate. Commands SHALL require the current Factory Run version or equivalent strong precondition and SHALL NOT permit a caller to submit an arbitrary next state, Assessment, Decision, candidate digest, or delivery success.

#### Scenario: Operator cancels a Factory Run
- **WHEN** an authorized client confirms cancellation using the current precondition
- **THEN** the server records one durable cancellation intent, propagates it through Factory-owned active Builds, and preserves completed evidence and history

#### Scenario: Operator requests stale delivery
- **WHEN** delivery is requested using a precondition from an older candidate or Decision
- **THEN** the API returns a stable conflict and does not publish repository state

#### Scenario: Operator resolves an escalation
- **WHEN** an authorized client supplies one permitted bounded escalation disposition
- **THEN** the server records the actor, reason, precondition, and chosen policy transition rather than accepting an untyped lifecycle state

### Requirement: Factory OpenAPI and authorization inventory
Every Factory command and query SHALL use the existing management actor, action, resource, authorization, visibility, request-correlation, error, idempotency, and OpenAPI drift contracts. Factory resources SHALL have stable authorization targets, and collection visibility SHALL be applied before ordering, filtering, aggregation, cursor creation, or evidence projection.

#### Scenario: Factory route is registered
- **WHEN** the server publishes its OpenAPI and authorization inventories
- **THEN** every implemented Factory operation has matching typed schemas, stable errors, action and resource mappings, and route/schema drift coverage

#### Scenario: Actor cannot observe the Factory Run
- **WHEN** policy denies visibility to a target run or its owning Project
- **THEN** detail, child collections, commands, counts, and cursors disclose neither the run nor its candidate or external identities

### Requirement: Factory source inputs have typed versioned management
The management REST API SHALL expose authorization-filtered discovery, inspection, validation, creation and immutable replacement of Project-owned Work Source input bindings and exclusive input groups. Representations SHALL expose safe Project-authorized connection/resource and source/reporter capability choices, installed repository choices, exact target Factory Configuration and Repository references, bounded Issue state/label predicates, input mappings, status mappings and enabled state without provider tokens or raw provider request payloads. Mutations SHALL require the existing idempotency and current-version preconditions. Validation SHALL return normalized input selection, safe incompatibilities and target/version details before activation.

#### Scenario: Client configures an approved defect input
- **WHEN** an authorized client selects a visible installed GitHub source, a visible target configuration, and the required `approved` and `bug` labels
- **THEN** validation and publication retain a typed immutable input binding under that Project and exact mutation replay returns the same version

#### Scenario: Client references a hidden source or target
- **WHEN** an input names a repository, source capability, target configuration or reporting grant unavailable to its Project
- **THEN** the API returns the safe authorization or validation outcome without revealing hidden resources or activating the input

### Requirement: Source previews and diagnostics distinguish discovery from execution
The management REST API SHALL expose bounded read-only selector previews and safe input/reporting diagnostics including effective selector, exact versions, last scan/progress, next retry, candidate dispositions and visible admitted Work/Run correlations. A preview SHALL use installed read authority, respect provider bounds and SHALL NOT reserve identities, advance production cursors, admit Work or write to GitHub. It SHALL NOT create/edit an internal Issue, attach a source or commit a refresh observation to task state. Diagnostics SHALL distinguish filtered, ambiguous, replayed, newly admitted, unavailable and projection-pending/exhausted states without claiming preview results or external labels are authoritative execution outcomes. Raw Issue bodies and provider secrets SHALL be excluded from preview and diagnostic summaries.

#### Scenario: Client previews an unrestricted label selector
- **WHEN** a client previews a visible bounded `open` Issue source without required labels
- **THEN** the API returns safe labeled and unlabeled candidate summaries and selector reasons without creating Runs or modifying scan progress

#### Scenario: GitHub returns a rate limit
- **WHEN** preview or discovery is deferred by the provider
- **THEN** diagnostics expose a safe scoped retry time instead of reporting no matching Issues or global server failure

#### Scenario: Preview runs with an internal-Issue consumer enabled
- **WHEN** an operator previews candidates also known to the task-card capability
- **THEN** preview creates no Issue/revision/association or synchronization intent and does not consume that capability's production refresh progress

### Requirement: Source diagnostics preserve native and optional internal task correlation
Source/reporting REST SHALL expose safe native task correlation separately from input-scoped Work/Run identity. An internal Issue reference SHALL be optional, supplied only by an enabled authoritative association capability and filtered by its current visibility. Missing or backfilling cards SHALL NOT block existing diagnostics or cause read-time task creation, guessed text-based association or hidden-task disclosure. Integration routes SHALL remain responsible for connections/grants, automatic inputs and supported stage effects; internal Issue creation/editing/execution and field-ownership/conflict-resolution commands SHALL use the task capability's own contracts. Manual task creation when that capability is enabled SHALL NOT require a connection or provider check.

#### Scenario: One native task has two admitted pipeline inputs
- **WHEN** an authorized client inspects both visible admissions
- **THEN** it sees common native correlation and distinct Work/Run references, plus the same internal Issue link only when the enabled association is visible

#### Scenario: Internal task association is hidden or unavailable
- **WHEN** the source remains visible but no permitted card association can be returned
- **THEN** diagnostics retain native and existing execution references without revealing the hidden task or fabricating an Issue

### Requirement: Stage source-update actions have typed configuration and provenance
The management REST API SHALL support configuring and validating source label-update effects for individual declared Flow stage outcomes through existing versioned Flow/action publication. Clients SHALL be able to select the original source binding, visible Reporter mapping and explicit labels to add/remove without entering provider wire payloads or credentials. Publication SHALL freeze the resolved mapping and reject conflicting or unauthorized effects. Diagnostics SHALL correlate each queued/applied/failed projection to its originating stage, outcome and action identity, including intermediate stages before the Run is terminal.

#### Scenario: Client configures label changes after an intermediate stage
- **WHEN** an authorized client configures a declared stage outcome to add and remove selected permitted labels
- **THEN** validation presents those exact source effects and publication retains them in the immutable Flow/action configuration independently of other stage outcomes

### Requirement: Reusable provider connections have versioned administration
The management API SHALL support authorized creation, inspection, validation, immutable replacement, disablement and dependency inspection of reusable named provider connections. Public metadata SHALL include stable connection identity, display name, installed provider/adapter reference, validated service endpoint, supported authentication/capability choices, safe resource references and configuration/readiness state. A connection SHALL NOT select a pipeline target or implicitly grant a Project access. Management SHALL reuse verified installed adapters and SHALL NOT accept executable uploads or arbitrary filesystem/credential paths. Provider identities and resource envelopes SHALL remain open to other installed providers without introducing native provider types into Factory execution. Mutations SHALL use current-version preconditions, idempotency and safe audit receipts.

#### Scenario: Connection metadata is published
- **WHEN** an authorized administrator creates a connection using a compatible installed provider and validated settings
- **THEN** publication returns a stable versioned identity and safe metadata without secrets, activated inputs or implicit Project grants

#### Scenario: Another installed provider is selected
- **WHEN** a compatible non-GitHub adapter advertises supported connection capabilities
- **THEN** the same administrative envelope accepts its opaque provider/resource identities while exposing only its actual installed capabilities

#### Scenario: Endpoint attempts to expand network access
- **WHEN** a proposed endpoint, redirect or native resource exceeds the trusted installation network/resource ceiling
- **THEN** validation rejects it before accessing credentials or making an unauthorized request

### Requirement: Credential setup and rotation are protected write-only operations
A separately authorized integration credential operation SHALL accept a bounded transient secret value or a permitted existing server-side handle, store it in protected server-side credential storage and return only a safe receipt/reference and configured status. It SHALL support replacement/rotation without read-back of existing values. Raw secret values SHALL NOT enter public metadata, ordinary database configuration/history, Work, idempotency request-body storage, audit, logs, URLs, errors or API responses. Secret submission SHALL use authenticated protected transport and request-body redaction. Private material publication and connection activation SHALL be recoverable under one stable administrative operation identity: partial preparation SHALL NOT expose an active unusable connection, and retries SHALL NOT create duplicate active versions or restore an earlier credential after a later rotation/revocation. Unreferenced failed preparations SHALL have bounded cleanup. Existing operator-installed handles SHALL remain usable without exporting their values.

#### Scenario: Secret submission succeeds or fails
- **WHEN** an administrator submits a valid or invalid token through the credential operation
- **THEN** both success and failure expose only safe classified outcomes, never the submitted value or private storage path

#### Scenario: Publication stops after private preparation
- **WHEN** a process stops between credential preparation and connection activation
- **THEN** the connection remains inactive, and retry resumes the same operation or bounded cleanup removes its unreferenced private preparation

#### Scenario: An old rotation request is replayed
- **WHEN** a previously completed rotation is replayed after a newer rotation or revocation
- **THEN** the API returns its original safe receipt without restoring old material or reauthorizing revoked access

### Requirement: Project access constrains connection resources and purposes
The management API SHALL support explicit versioned Project access to selected connection resources and purposes, distinguishing task reads, task updates, repository reads and Delivery. Publication SHALL require authority to manage the connection grant and the target OctaCity Project. Integration administration, credential management and pipeline use SHALL be separately authorized. Enumeration, validation, input publication and each protected runtime operation SHALL enforce current Project access and installed ceilings before exposing protected material or hidden resources. Remote token permissions SHALL NOT widen a Project grant, and ordinary pipeline publication SHALL NOT modify it.

#### Scenario: Pipeline editor has read-only task access
- **WHEN** a Project is granted task reading but not task updates or Delivery
- **THEN** its editor can select a compatible read input but cannot enable reporting/publication even if the installed token has broader remote permissions

#### Scenario: Caller references an ungranted connection
- **WHEN** a client lists resources or submits an input for a connection unavailable to its Project
- **THEN** the API denies the operation without enumerating hidden provider resources or revealing credentials

### Requirement: Connection checks are bounded and read-only
The management API SHALL expose a separately authorized bounded connection check that verifies installed configuration, authentication, permitted resource identity/access and supported capability readiness through the verified provider. It SHALL distinguish missing configuration/credential, denied authentication/access, unsupported or unverified capabilities, throttling and unavailability. It SHALL NOT mutate provider resources, grant authority, start workers, admit Work or advance production cursors. An enabled internal-Issue consumer SHALL NOT turn a check into task creation, revision/association publication or synchronization progress. Write readiness that cannot be verified without mutation SHALL remain explicitly unverified rather than be asserted or tested with a write.

#### Scenario: Reading is ready but writing is unverified
- **WHEN** a read-only connection check confirms resource access but cannot prove task-update authority
- **THEN** it reports those results separately, makes no label/state/branch/review mutation and does not grant write access

#### Scenario: Provider is unavailable during a check
- **WHEN** a permitted connection check is throttled or receives a transient failure
- **THEN** the API returns a scoped safe deferred result without reporting an empty resource list or changing pipeline progress

### Requirement: Connection lifecycle preserves accepted work and current revocation
Connection/resource replacement SHALL retain referenced immutable versions and SHALL NOT silently redirect existing inputs or pending reporting to another endpoint, adapter or native resource. Credential rotation within the same logical scope SHALL preserve connection/input/admission identities. Disablement and Project-access revocation SHALL block subsequent protected operations, including retries of retained intents, without rewriting accepted Work/Run/Flow or falling back to other credentials. Retirement SHALL expose authorized dependency information, prevent destructive removal of referenced configuration/material, and retain safe history. Adoption of existing installed connections SHALL preserve original identities and SHALL NOT activate inputs or widen grants automatically.

#### Scenario: Connection changes while an old projection is pending
- **WHEN** an administrator publishes a replacement endpoint or native resource
- **THEN** the old projection retains its exact scope and either uses its still-authorized retained version or reports a bounded failure, never writes to the replacement resource

#### Scenario: Access is revoked before retry
- **WHEN** a Project's task-update grant is revoked after an action was accepted
- **THEN** retry cannot make a new provider write, and the original accepted result and finite reporting history remain retained

#### Scenario: Referenced connection is retired
- **WHEN** an administrator attempts to remove a connection used by inputs or pending reporting
- **THEN** the API shows only authorized dependencies and requires a safe disable/retention path rather than deleting referenced configuration or secrets

### Requirement: REST manual Issue creation and revision commands
The management API SHALL expose bounded visible Issue listing, manual creation, safe card reads, authorized requirements/revision reads and editable-field revision commands independently of Factory configuration and external providers. Creation/editing SHALL use closed generated schemas, scoped idempotency and current Issue-version preconditions where applicable. Clients SHALL supply neither execution state, accepted evidence/Decision, authenticated actor identity, credentials nor arbitrary provider payloads. Generic metadata edits SHALL NOT bypass explicit status transitions or reviewed workflow adoption. Source-owned field edits SHALL be rejected with safe ownership feedback. An Issue save SHALL create no Work or execution.

#### Scenario: HTTP-only client creates and edits a task
- **WHEN** an authorized client creates a manual Issue and edits it using its returned version
- **THEN** the API returns stable identity/key and exact revision receipts without a provider, repository, model or pipeline prerequisite

#### Scenario: Edit response was lost
- **WHEN** the client replays its exact frozen edit after another revision exists
- **THEN** it receives the original logical receipt rather than a fresh edit against the newer head

#### Scenario: Client attempts an execution-state setter
- **WHEN** an Issue mutation supplies an acceptance, Run-success, candidate or permission field
- **THEN** validation rejects it without changing execution authority

### Requirement: REST Project workflows and Issue transitions are explicit versioned contracts
The API SHALL expose authorized bounded Project workflow discovery/validation/immutable publication/default selection, Issue workflow/status reads, permitted transition choices, explicit preconditioned transition commands, reviewed workflow adoption and paginated status history. Generated schemas SHALL expose ID/name-only ordered status entries, a required workflow-level `initial_status_id` and bounded unique `terminal_status_ids` referencing those entries (an empty terminal set is valid), and SHALL reject legacy status flags. They SHALL identify stable statuses/edges, current workflow and Issue/status versions, allowed origins, supported evidence requirements and safe ownership/applicability reasons. Workflow administration, manual movement and execution controls SHALL have separate actions/rights; reads SHALL reserve no transition. Mutations SHALL use scoped replay and current preconditions, and retired/replaced versions SHALL remain readable when referenced. Workflow adoption SHALL validate explicit current-to-target status correspondence, mapping compatibility and field ownership without migrating Work or dispatching provider effects. Transition commands SHALL call shared business policy rather than accept an arbitrary desired Run state or bypass generic metadata restrictions.

#### Scenario: Operator manages a custom workflow through HTTP only
- **WHEN** an authorized client validates/publishes custom status names and allowed edges and selects a default
- **THEN** it receives immutable identities/version receipts and new tasks use the initial status without configuring Factory or an integration

#### Scenario: Two clients race a status move
- **WHEN** both submit moves against the same Issue/status precondition
- **THEN** at most one new move commits, the loser receives a safe conflict and winning exact replay returns its original history receipt

#### Scenario: Status query exposes a restricted move
- **WHEN** ownership, evidence or current applicability prevents a transition
- **THEN** authorized clients receive safe reasons and cannot acquire mutation authority from enumerating the choice

### Requirement: REST pipeline status actions and external mapping stay separate
Existing Flow/action publication SHALL expose typed Issue-status action choices using visible exact workflow/transition references and declared outcome/evidence bindings, without provider payloads or credentials. Validation SHALL check action/target compatibility and reject known missing Issue requirements, unsupported transitions and conflicting producers. The external mapping contract SHALL separately expose compatible internal status IDs, native supported observations/effects, authority/direction and unmapped/ambiguous/conflict conditions through existing source-link/definition management. Accepted action status receipts SHALL retain exact Issue/workflow/execution/action provenance independently of external projection receipts. Current requirements/applicability failures SHALL remain explicit and SHALL NOT be retried as a new intent against the latest card.

#### Scenario: Client adds a local status action without a source
- **WHEN** an authorized Flow author binds a permitted declared outcome to an installed Issue-status action for Issue-backed execution
- **THEN** publication needs no connection/Reporter and action progress identifies its local transition independently of execution and synchronization

#### Scenario: External mapping is ambiguous or unsupported
- **WHEN** a client requests multiple matching targets, incompatible workflow status references or a native operation not advertised by the installed adapter
- **THEN** validation/observation exposes the exact safe condition without inferring a business transition or offering a provider-specific bypass

### Requirement: REST Issue execution requests preserve ordinary admission
The API SHALL expose bounded Issue execution history, explicit reviewed execution requests and request-status reads. Commands SHALL bind the observed Issue revision, exact visible target/repository and input mapping; validate ordinary admission authority and prerequisites; and expose pending publication/admission versus a durably linked Work/Run. Replay SHALL resume the original request and return its exact outcome after interrupted publication, admission, association or acknowledgement. Reads SHALL link to existing Factory Run/Build routes. Later intentional execution SHALL require a distinct request, while existing retry controls SHALL remain unchanged.

For a published Issue-snapshot target, the request/review SHALL select exact Issue version and bounded field/material inputs without predecessor_run. Responses/detail SHALL identify original snapshot/definition versions, field/evidence coverage, material identities/digests, optional omissions and admission decisions. Missing, stale, incompatible, oversized or inaccessible data SHALL have bounded field/material diagnostics. Client values/bodies/provenance SHALL NOT replace server-resolved sources. The current API SHALL also support explicitly selected producer-result input with exact source checks and replay; no superseded request encoding is required.

#### Scenario: Client starts another pipeline for an Issue
- **WHEN** it confirms a new request against an exact revision and authorized target
- **THEN** the returned execution is retained under the same Issue with its own immutable Work/Run and prior executions remain addressable

#### Scenario: Client retries a partially admitted request
- **WHEN** the same request is submitted after restart with a lost admission acknowledgement
- **THEN** the API recovers its original Work/Run association without a second execution

#### Scenario: Issue changed before execution confirmation
- **WHEN** the submitted reviewed Issue version is no longer current
- **THEN** the API returns a conflict without silently selecting new content or invoking ordinary admission

#### Scenario: Headless client starts delivery from current Issue data
- **WHEN** it submits a reviewed current Issue revision to a compatible Issue-snapshot Configuration without a predecessor Run
- **THEN** ordinary admission freezes its requirements and selected classification with one recoverable Work/Run association

#### Scenario: Client supplies an arbitrary accepted flag
- **WHEN** a request attempts to use a metadata field or forged producer/evidence reference as permission to bypass snapshot admission checks
- **THEN** the API rejects the unsupported or unauthorized claim without publishing an execution

#### Scenario: A client reviews selected supplementary text
- **WHEN** an authorized request selects a retained Issue comment and exact Issue-owned or explicitly linked Project document under the target's input contract
- **THEN** review and admitted detail identify the selected sources, owners, publications and digests while body access remains independently authorized and later publications cannot substitute input

### Requirement: REST source association and synchronization are capability-scoped
The API SHALL expose the current optional primary source association, versioned mapping and field ownership, synchronization observation/desired-state metadata and safe conflict resolution for a visible Issue. Explicit source attachment SHALL use authorized connection/native resource choices and verify one-link scoped uniqueness. Mapping changes SHALL reuse existing definition/integration management, expose only supported directions and effects, and require their own current versions and independent grants. Synchronization resolution SHALL bind the exact Issue/link/field conflict and reviewed desired state or policy; it SHALL NOT accept a raw credential, endpoint, unconditional overwrite or new execution instruction.

#### Scenario: Manual task is linked explicitly
- **WHEN** a permitted client attaches an unlinked Issue to an authorized unassociated native task after reviewing ownership
- **THEN** the source association and exact mapping are retained without a provider-created ticket or automatic Run

#### Scenario: Write access is missing during resolution
- **WHEN** a client attempts to push a desired state without the required current Reporter grant
- **THEN** denial occurs before a provider call and preserves task and execution history

#### Scenario: Client inspects failed outbound synchronization
- **WHEN** an accepted result has a pending or exhausted source update
- **THEN** the API distinguishes that synchronization condition from successful execution and returns bounded safe provenance

### Requirement: REST Issue history and results preserve exact subjects
Card and child reads SHALL publish bounded links to requirements revisions, execution requests, Work/Run/Flow/cycle/attempt/Build identities and exact candidate/evidence/assessment/Decision results. They SHALL expose task metadata, all active execution facts and synchronization state separately, including historical/unavailable/stale observations. AI profile/model and worker identities SHALL depend on retained visible facts. Log links SHALL use existing authorized readers. Existing admission/Run responses SHALL gain Issue links only as additive optional metadata; old URLs, clients and command bodies SHALL remain valid.

#### Scenario: Client requests current verification results
- **WHEN** evidence is missing, superseded or belongs to an earlier execution/candidate
- **THEN** the API returns exact state and subject references without deriving acceptance from the Issue status or a completed Build

#### Scenario: Old Artifact-admitted Work has no linked Issue yet
- **WHEN** a legacy client follows its existing Run URL before backfill completes
- **THEN** discovery and controls remain usable without read-time creation or provider access

### Requirement: REST operator-only Issue discussion retains scoped replay
The API SHALL expose bounded dedicated comment body reads and idempotent plain-text append commands for a visible Issue, with optional one-level same-Issue root replies. Actual actor provenance SHALL come from management context. Exact replay SHALL preserve the original logical outcome and changed reuse SHALL conflict. Appending or reading comments SHALL not execute commands, update Context or authorize approval. A separate authorized Issue material selection and reviewed/configured snapshot request SHALL be required to consume selected comment text as data in a new execution. Audit, list/card summaries and queue payloads SHALL exclude bodies; dedicated body reads SHALL apply no-store. Discussion rights SHALL grant neither Issue execution nor Factory control rights.

#### Scenario: Comment append is denied
- **WHEN** a client lacks Issue discussion permission or cannot observe its parent
- **THEN** denial precedes comment storage, sequence/replay allocation or mutation audit and discloses no hidden target

#### Scenario: Another security scope reuses a key
- **WHEN** a different management scope submits an already-used append key
- **THEN** it cannot obtain the first scope's comment or replay outcome

#### Scenario: A discussion-only client attempts snapshot consumption
- **WHEN** a caller can append a comment but lacks Issue material mutation or execution authority
- **THEN** those separate operations are denied without widening its grants or exposing another selected body

### Requirement: REST actionable Factory decision discovery spans Issue executions
The API SHALL expose bounded Project/global operator-action collections and an Issue-scoped view across its associated Work. Items SHALL identify exact target, permitted command, declared schema/disposition contract, current strong Run precondition, deadline and subject/reason. Resolution SHALL use existing response, bound-operation and retry endpoints with `Idempotency-Key` and Run `If-Match`; no Issue-version substitution, independent close-item or approve-Issue endpoint SHALL exist. Commands SHALL revalidate current eligibility regardless of the read projection.

#### Scenario: Client resolves a declared clarification
- **WHEN** it submits the item's declared value to the exact existing endpoint using the observed Run precondition
- **THEN** one intent is recorded and observation distinguishes that receipt from later owner completion

#### Scenario: Issue edit occurs before a control command
- **WHEN** its metadata changes without changing the target Run's eligibility
- **THEN** the control still uses its exact Run precondition and cannot be redirected to another execution by the Issue head

### Requirement: Issue routes share security pagination and generated contracts
Every new Issue/revision/execution/source/synchronization/discussion/result/action operation SHALL use the current authorization/action/resource and OpenAPI inventories, closed bounded schemas, safe errors/correlation and current visibility before projection/counts/order/cursors. Cursors SHALL bind normalized scope, filters, selected execution and declared observation contract. Dedicated task/revision/comment content and logs SHALL retain separate authorization and no-store policy; source text, command values and secrets SHALL not appear in URLs, cursor payloads, operational logs or generic errors. Query routes SHALL produce no task creation, backfill, provider dispatch or execution reservation.

#### Scenario: Cursor belongs to another Issue or execution
- **WHEN** a client reuses a history/result/discussion cursor for a different target or observation
- **THEN** the API returns a stable invalid-cursor outcome without continuing the original stream

#### Scenario: Hidden Issues surround a page
- **WHEN** matching hidden or no-longer-visible records exist
- **THEN** page items, counts and continuation metadata derive only from visible matching records

#### Scenario: Legacy client controls a Run
- **WHEN** it uses its existing Factory command body and headers without Issue metadata
- **THEN** authorization, replay, eligibility, concurrency and receipt semantics remain compatible

### Requirement: REST property choices and relationships support the complete card
The API SHALL expose bounded authorized Project property-definition publication/history and choices including supported types/bounds, retained retired values and assignee-directory availability. Issue create/edit SHALL accept optional assignee, labels, due date and configured planning properties under current Issue/definition versions without requiring provider or Factory setup. Parent edits and bounded child reads SHALL enforce same-Project visibility and atomic cycle rejection. Definition administration SHALL have separate rights; assignment SHALL not claim authenticated actor identity, grant access or start work. Closed generated schemas SHALL reject unsupported values, hidden identities and reserved status/execution fields. Exact edit replay SHALL retain the original revision after later planning changes.

#### Scenario: HTTP client edits optional properties without a directory
- **WHEN** it reads unavailable person-directory choices and submits a valid unassigned manual task with configured planning values
- **THEN** the task is created without an identity-provider/Factory prerequisite and the response distinguishes responsibility from the actual management actor

#### Scenario: Client attaches a hidden or cyclic parent
- **WHEN** the supplied parent fails visibility, owning Project or current acyclic relationship checks
- **THEN** the mutation is rejected before partial revision/replay/audit publication and no hidden relationship metadata is returned

### Requirement: REST journals and result panels provide bounded exact detail
The API SHALL expose exact execution journal hierarchy/event references and separately pageable check/artifact observations with selected execution/candidate/review-revision binding and declared coverage. Generated contracts SHALL publish available event categories, measurement availability, safe summaries, continuation/gap semantics and authorized existing detail/log/download targets. Content/preview expansion SHALL use dedicated bounded authorized readers with no-store/redaction policy; generic list responses SHALL not aggregate log bodies or private transcripts. Visibility SHALL precede paging/counts and missing/unsupported/expired facts SHALL remain explicit. Query reads SHALL reserve no execution, contact no provider or run a tool.

#### Scenario: Client continues another execution's journal
- **WHEN** a journal/result cursor is reused with another execution, stream or selected subject
- **THEN** the API rejects continuation without exposing the original stream or silently substituting the current Run

#### Scenario: Artifact list is visible but content is restricted or expired
- **WHEN** a client expands a retained item without current content access or availability
- **THEN** the dedicated reader denies/reports unavailable independently and the list grants no body/download privilege

### Requirement: REST review associations use separate read capability and retained observations
The API SHALL expose bounded Issue PR/MR associations and supported retained review/check metadata through provider-neutral schemas. Explicit attachment SHALL use authorized installed code repository/native review references, current Issue preconditions, scoped replay and independent read grants rather than raw credentials or arbitrary remote URLs. Observation capability availability and safe stale/blocked/error states SHALL be generated facts; public card GETs SHALL perform no provider dispatch. Trusted receipt or explicit attachment provenance SHALL distinguish verified execution lineage from an organizational link. These commands SHALL not mutate a forge, merge code or move Issue business status.

#### Scenario: Client attaches a review to a manual Issue
- **WHEN** it confirms an authorized code-repository review reference with valid current preconditions
- **THEN** one association is retained without requiring a primary ticket source, another Run or merge permission

#### Scenario: Card refresh occurs during provider failure
- **WHEN** retained review metadata exists but its observation is stale or unavailable
- **THEN** the API returns that condition with the original revision/provenance and no fabricated fresh check result or hidden network call

### Requirement: Project-owned Factory role and profile management
The REST API SHALL expose bounded authorization-filtered starter template, role, profile, exact-version, and compatible installed-choice discovery; side-effect-free normalized validation; idempotent creation and immutable-version replacement of Project-owned roles/profiles; and narrow Project skill-folder import. Role/profile contracts SHALL expose name, uploaded raster avatar, description, ordered instructions and role-owned shared skills, agent concurrency, runtime/model/thinking level, environment values or logical secret references, CLI arguments, MCP and existing external integration bindings. Console AI-agent creation and editing SHALL use these role/profile contracts and identities, without another registration endpoint or reuse of CI/CD worker enrollment. Template instantiation SHALL be an explicit command with exact template provenance and resolved Project choices. Commands SHALL use existing management authorization, audit, stable safe errors, idempotency, and current-version preconditions. Historical definitions referenced by retained Runs SHALL remain addressable under their visibility and retention contracts. Literal provider/integration/MCP credentials SHALL NOT be accepted as role/profile content; secret environment settings SHALL use existing authorized logical references, and generic collections/audit SHALL expose safe metadata rather than raw instructions, environment values, CLI contents or skill bytes.

#### Scenario: Operator creates a custom role from a template
- **WHEN** an authorized client confirms a validated template copy with resolved compatible profiles and one idempotency key
- **THEN** the API publishes the Project-owned versions, returns their exact references, and replays the same receipt after response loss without duplicate definitions

#### Scenario: Replacement precondition is stale
- **WHEN** a client replaces a profile against an outdated current version
- **THEN** the API returns the existing precondition/conflict classification and publishes no version

#### Scenario: Reader cannot access another Project
- **WHEN** a client lists, reads, validates, or references a role/profile outside its authorized Project scope
- **THEN** authorization is applied before disclosure, visible counts/cursors exclude hidden definitions, and errors do not reveal their contents

#### Scenario: Validation is requested
- **WHEN** a client submits a bounded role/profile draft or stage-selection policy for validation
- **THEN** the API returns normalized exact selections and safe incompatibility reasons without publishing definitions, invoking a provider, resolving credentials, or starting execution

#### Scenario: Client imports a custom skill folder
- **WHEN** an authorized client submits a bounded reviewed relative-path manifest, exact folder-file bytes and an idempotency key
- **THEN** the API uses existing staged retained-content storage to publish one verified immutable skill bundle into the Project's authorized choices, replays its original receipt after response loss, and exposes no partial bundle on failure

### Requirement: Stage profile-selection controls are explicit and replay-safe
The REST API SHALL accept explicit stage profile overrides in Work admission and an authorized preconditioned command to select a profile for an exact eligible undispatched stage occurrence or pending selection. The command SHALL address the admitted stage/attempt and pinned profile reference, SHALL retain actor and immutable intent, and SHALL use the same atomic Run-version, cancellation, deadline, ownership, and replay checks as other Factory controls. A recorded selection intent SHALL NOT be represented as dispatched execution or successful stage completion. Commands SHALL reject choices after dispatch commitment, foreign/unpinned/incompatible references, and stale targets without silent retargeting or fallback.

#### Scenario: Operator resolves a pending choice headlessly
- **WHEN** a client submits a valid pinned profile for the exact pending target using the observed Run precondition and idempotency key
- **THEN** the API records one selection intent and returns a receipt, and only the fenced Flow owner later consumes it for ordinary Build dispatch

#### Scenario: Identical selection is retried after progress
- **WHEN** the same authorized selection intent is retried after its original acceptance and subsequent owner progress
- **THEN** the API replays its original receipt rather than creating another selection, Build, or version

#### Scenario: Admission contains an override for an undeclared stage
- **WHEN** a client supplies an override whose immutable Flow path or profile candidate is not admitted by the selected configuration
- **THEN** admission fails safely without creating partial Work or invoking automatic selection

#### Scenario: Explicit override conflicts with dispatch
- **WHEN** a stage's Build intent was committed before an override command's atomic eligibility check
- **THEN** the command returns a safe conflict and cannot modify that Build's execution package

### Requirement: Safe profile-selection diagnostics and API inventory
REST Factory diagnostics SHALL expose exact role/profile/selection identities, effective safe model/reasoning metadata, selection mode and policy version, matched rule or safe provider receipt linkage, reserve reason, dispatch linkage, and any current pending manual choice with eligible candidates and deadline. Sensitive task, rule-input, instruction, skill, or provider content SHALL require dedicated authorized content access and SHALL NOT appear in generic diagnostic, log, audit, or error payloads. New contracts, bounds, purposes, errors, preconditions, authorization mappings, and replay semantics SHALL be included in OpenAPI, fixtures, generated clients, and the management authorization inventory.

#### Scenario: Operator investigates reserve selection
- **WHEN** an authorized client reads a stage that used a reserve after a provider timeout
- **THEN** diagnostics identify the failed method, safe timeout code, exact reserve and package identities, and later Build linkage without exposing raw provider input

#### Scenario: No role feature is configured
- **WHEN** an existing client admits or reads a statically bound Factory Run
- **THEN** its previous request contract remains accepted and optional role-selection metadata does not become mandatory

### Requirement: Plugin model catalog and explicit refresh
REST SHALL expose Project-authorized cached plugin model/parameter metadata and explicit bounded refresh through the existing role-profile capability mechanism. Reads and validation SHALL NOT invoke discovery or models. Refresh SHALL preserve published profile history and the previous usable snapshot on failure. Ordinary profile publication SHALL accept manual model identifiers under the registered plugin contract and existing installed authority. Responses SHALL contain no credentials. Exact skill inventory/file reads SHALL retain their existing authority and no-store behavior.

#### Scenario: Refresh and manual publication use the same capability
- **WHEN** an authorized operator refreshes suggestions and publishes a manually entered model
- **THEN** validation and execution use the same plugin-owned contracts and retain the selected model independently of subsequent catalog refresh

### Requirement: Reviewed AI-agent deletion endpoint
The REST API SHALL expose `DELETE /api/v1/projects/{project_id}/factory-roles/{role_id}` with Project Delete authorization, `Idempotency-Key` and strong `If-Match`. It SHALL return a no-store receipt containing disposition, exact role reference and original deletion time. Stale current versions SHALL return 412. Replays SHALL reauthorize and return the original receipt without new audit/outbox evidence. Authorized exact-version history SHALL remain readable after deletion.

#### Scenario: Delete and replay a reviewed AI agent
- **WHEN** an operator submits and retries the same authorized version-fenced delete command
- **THEN** one deletion is committed, replay returns its original role/time, current catalogs omit the agent and exact historical reads still succeed

### Requirement: Released automatic-input management is operationally complete
When automatic intake is installed, the released server SHALL compose protected input/group discovery, exact-version reads, choices, validation, immutable publication, read-only preview, retained dependencies and Source/Reporter diagnostics over the same authoritative stores and compatible installed selections used by execution. Valid requests SHALL NOT fail because an advertised handler was omitted. Empty history SHALL return a bounded successful empty collection. Missing installation, incompatible profile, denied grant, stale version and provider outage SHALL retain distinct safe outcomes. Source support SHALL remain optional for manual Issues and manual Factory admission.

#### Scenario: Granted integration is selected in a pipeline
- **WHEN** an authorized operator opens automatic-input settings for a visible Factory Configuration and a currently granted resource with compatible installed Source/preparation support
- **THEN** the API supplies authorized choices/current inputs and accepts an explicitly confirmed versioned publication without repeated credential entry or an inferred import/default-selection change

#### Scenario: No input has used the connection
- **WHEN** a visible Project has no matching current inputs or retained dependencies
- **THEN** its bounded history/list request returns an empty successful page rather than an unavailable-handler error

#### Scenario: Source support or authority is missing
- **WHEN** a request depends on an uninstalled capability or resource outside the current Project grant
- **THEN** a safe capability/authorization result is returned before provider invocation without disclosing hidden resources or private configuration

#### Scenario: Publication response is lost
- **WHEN** input/group publication commits and the client retries the frozen intent/key after losing its response
- **THEN** the original version is returned without duplicate worker activation or admission

### Requirement: Released Project source controls reach existing Issue consumers
The protected API SHALL allow a permitted operator to discover compatible Source choices, preview bounded native candidates and explicitly review import activation or import for a Project before an internal Issue exists, without requiring a Factory target or code Repository. Import/refresh SHALL use the existing canonical Issue and observation contracts, current grants and bounded durable ownership. Current versions, enable/disable intent and replay SHALL remain explicit. Existing per-Issue attachment, mapping, pull, synchronization and conflict-resolution operations SHALL be composed against compatible installed profiles. Source credentials, URLs, private paths or opaque fabricated task identities SHALL NOT substitute for authorized choices. Import activation, execution-input activation and field/status synchronization SHALL retain independent intent and authority.

#### Scenario: Project has a Source but no Factory Configuration
- **WHEN** a permitted operator previews and explicitly enables its compatible installed Source import
- **THEN** the API retains the reviewed control and imports the canonical visible Issue under existing creation rules without a Factory Configuration, execution profile, Work or Run

#### Scenario: Concurrent requests import the same native task
- **WHEN** authorized imports in one Project/security partition observe the same installed native resource/item
- **THEN** they resolve one canonical Issue and retain their replay/provenance without merging unrelated tasks or disclosing a hidden canonical Issue

#### Scenario: Workflow default changes after import
- **WHEN** another workflow version becomes the Project default after an Issue was imported
- **THEN** subsequent source/mapping operations retain that Issue's existing workflow pin until explicit adoption and reject stale or incompatible review without silently migrating it

#### Scenario: Import or pull is disabled
- **WHEN** an operator disables Project import discovery or a retained link's pull through the appropriate current reviewed control
- **THEN** subsequent reads obey that control's scope without deleting task/history, enabling execution or substituting another credential

### Requirement: Runtime diagnostics distinguish configuration from intake progress
Diagnostics SHALL distinguish installed support, current read/write grants, import/input activation, supervised consumer availability, observation/import disposition, canonical Issue, admitted Work/Run and external delivery. Configuration/read checks and previews SHALL NOT be evidence of import, execution or successful reporting. Safe classified reasons and request correlation SHALL identify a relevant next action without private paths, raw provider responses, credential values or task bodies. Runtime faults SHALL remain scoped to affected consumers/inputs/effects.

#### Scenario: Provider is throttled after activation
- **WHEN** an enabled Issue consumer or execution input receives bounded provider retry advice
- **THEN** diagnostics report its deferred progress while retained Issues/results and manual readiness remain available

#### Scenario: Local status commits while reporting is pending
- **WHEN** an accepted configured Issue transition or Work-backed action queues an external update that has not completed
- **THEN** diagnostics retain the exact authorized subject/mapping/source correlation and pending/conflicting/exhausted delivery separately from the accepted local status and execution result

### Requirement: Project preset resolution returns ordinary reviewed drafts
The management API SHALL expose one bounded Project-visible preset discovery/resolution contract shared by supported Factory presets. The triage preset SHALL advertise its version, typed parameter choices and required installed capabilities and SHALL resolve exact authorized Role/Profile, repository, context, input and effect selections into ordinary Flow/Configuration drafts. Resolution SHALL be read-only and SHALL NOT publish a role, input, credential, grant, managed document or Run. Unavailable dependencies SHALL produce actionable safe reasons without exposing hidden references or private installation paths. Ordinary validation and publication SHALL recheck current authority and exact parents with existing mutation preconditions and idempotency.

The generated API contract SHALL mark preset discovery and resolution as deprecated compatibility operations and direct new authoring to the common Flow and Configuration contracts. Existing preset clients SHALL retain their original schemas, authorization and read-only behavior.

Selected MCP connections SHALL use existing Runtime/Profile settings and safe credential-reference metadata, with separate access scopes and no secret values. Resolution SHALL NOT call an MCP server or inspect secret values. Model-driven duplicate investigation SHALL use MCP tools; this preset SHALL introduce no duplicate-search REST API or provider-specific external-MCP wrapper contract.

Schema integer bounds outside the exact JavaScript integer range SHALL be emitted
as canonical signed decimal strings. The shared schema contract SHALL accept both
legacy JSON integer bounds and canonical decimal strings within the signed 64-bit
range. Browser review and republication SHALL preserve the original internal
schema, immutable references and digests; conversion SHALL NOT narrow bounds,
rewrite stored definitions or alter arbitrary constant/result data.

#### Scenario: A browser reviews a schema with a 64-bit bound
- **WHEN** the resolver returns an integer bound of `9223372036854775807` and Console validates or publishes the reviewed definition
- **THEN** the wire bound is the exact string `"9223372036854775807"`, the server restores the original integer, and its schema/reference digest is unchanged

#### Scenario: A headless client prepares triage
- **WHEN** an authorized client selects visible exact dependencies through preset discovery and resolution
- **THEN** it can validate and publish the returned ordinary drafts using the same publication contracts as Console without a separate triage lifecycle API

#### Scenario: A dependency changes after resolution
- **WHEN** a selected Profile, grant, workflow or effect scope is no longer valid before publication or activation
- **THEN** the command fails with the applicable precondition/capability error and does not silently rebind or enable a partial setup

### Requirement: Configuration readiness distinguishes execution from reporting claims
An exact Configuration/Repository readiness query SHALL expose bounded visible observations for the required executable profiles, qualified Agent/enforcement, input/context dependencies and configured Source/Reporter scope, with observation freshness and actionable blocked/unknown reasons. Missing or stale required execution facts SHALL prevent executable-ready claims. Successful read authentication SHALL NOT establish native write permission; internally configured reporting and unverified external write permission SHALL be distinguishable. The query SHALL perform no provider/model request, secret-value access, publication, execution, budget or lease reservation and SHALL NOT confer future dispatch authority.

Required observations SHALL include OctaCity MCP availability and scoped authentication, the selected AI plugin's qualified native MCP transport/authentication and evidence-capture support, and per-connection secret-reference/read-only scope compatibility. AI-provider authentication, MCP read authority and server Reporter write authority SHALL remain separate facts. Missing, stale or unsupported required MCP facts SHALL block executable-ready claims without making a live MCP request during the query.

#### Scenario: Only metadata authoring is installed
- **WHEN** a triage configuration references a visible Runtime with no compatible executable Agent path
- **THEN** readiness reports that execution prerequisite as blocked or unknown rather than using server health or model suggestions as proof of readiness

#### Scenario: Read access works but native write permission is unverified
- **WHEN** current installed update scope and Project grants exist but the provider has not confirmed a write
- **THEN** the report preserves that unverified reporting fact independently from executable readiness and never labels delivery confirmed

#### Scenario: MCP settings exist without usable scoped execution
- **WHEN** a selected connection lacks qualified plugin authentication, read-only/resource scope or required result capture
- **THEN** readiness reports the specific blocked or unknown MCP prerequisite using safe metadata without resolving tokens, calling tools or borrowing Reporter authority

### Requirement: Triage results use ordinary authorized execution reads
Management schemas and generated clients SHALL expose triage's retained schema-validated results, accepted outcome/evidence references and original Work/Run/optional canonical Issue correlation through ordinary execution reads. Decision facts, assessment text, reproduction evidence, local status and Reporter receipts SHALL remain distinguishable. Reads SHALL be bounded and visibility-filtered and SHALL NOT invoke models, refresh a provider or mutate planning/status fields.

#### Scenario: A user inspects a completed classification
- **WHEN** an authorized client opens the retained Run or associated Issue result
- **THEN** it can distinguish classified priority/component/size, verified versus unresolved reproduction and pending versus applied GitHub effects with exact originating stage references

### Requirement: Headless authoring can create the first executable pipeline
Project-visible typed authoring choices SHALL expose compatible installed execution/result bindings, gate policy parameter/result contracts, exact Role/Profile references, supported resource modes and safe prerequisite reasons without consulting an existing Flow as the source of those bindings. Shared normalized validation SHALL support an empty starting draft and operator-authored schemas, goals/criteria, steps, projections and effects. It SHALL accept the pipeline's available code source declarations and each step's explicit attachment separately, enforce declared ceilings and current authorization, and reject undeclared, dangling or overbroad attachments. Declaring availability SHALL cause no checkout or implicit step attachment. It SHALL perform no model/MCP/provider call, credential-value read or publication. Flow/Configuration publication, Source preview and activation SHALL retain their ordinary independent versioned commands. No triage-shaped request SHALL be necessary.

#### Scenario: Client has no previous Flow reference
- **WHEN** a headless client discovers capabilities in a new Project and constructs two reasoning steps and their configured gates
- **THEN** it can validate and publish them with the same exact bindings and safety checks as Console, without a preset or a copied execution node

#### Scenario: Choice changes before publication
- **WHEN** a selected capability, Profile, document version, repository permission or Reporter grant becomes unavailable after validation
- **THEN** publication or dispatch rejects the stale/unauthorized selection without silently repinning, exposing secrets or enabling a partial configuration

#### Scenario: Client edits a task while retaining its executor
- **WHEN** a headless client submits changed step instructions/result contracts with unchanged Role/Profile references
- **THEN** common validation and immutable Flow publication retain the explicit step assignment independently of those references, enforce compatibility and policy, and do not rewrite the reusable agent or existing Runs

### Requirement: Authoring validation explains effective execution constraints
Shared read-only authoring validation SHALL expose effective budget, concurrency and permission constraints with applicable scopes and safe origin references/explanations using existing policy owners. Results SHALL distinguish requested settings, enclosing ceilings, cumulative budgets, inherited values and unresolved/unsupported enforcement rather than invent a single unscoped minimum. Console and headless clients SHALL receive the same authoritative normalization. Returning these explanations SHALL not grant permissions, read secret values, invoke providers or replace current publication/dispatch authorization checks.

#### Scenario: Client requests a limit above an enclosing bound
- **WHEN** a draft exceeds an applicable Project/Configuration/Flow/Profile bound
- **THEN** validation identifies the affected setting, requested value, applicable bound and origin without silently changing policy or publishing the draft

### Requirement: Project document management remains separate from attachment
The API SHALL reuse Project input document discovery, exact authorized content reads and immutable publication for shared Project documents in Project settings, explicit link-existing-Project-document actions and step selectors. Project document collections/selectors SHALL exclude Issue-owned documents and Project document content endpoints SHALL NOT return them, even when the caller can access both owners. Metadata collections SHALL remain bounded and content-free; body reads SHALL enforce current Project/content authorization, retention and no-store behavior. Publication SHALL not attach the result to an Issue or step, replace process criteria, enable intake or mutate accepted Runs. New criteria content SHALL be frozen through existing managed-input publication with stable replay before admission.

Common authoring SHALL accept a bounded collection of exact Project document references with explicit instruction/reference roles for each step and normalize them to existing typed Context bindings. It SHALL require no fixed goals/rules/supporting-document slots. Document names or content SHALL not infer instruction authority. Selected instructions SHALL retain existing controlling-policy semantics; reference material SHALL remain data, and neither role SHALL grant execution permissions. Explicit Profile requirements and independently required Project policy SHALL remain enforced. Explicitly linking a Project document to an Issue SHALL retain its Project owner and exact existing publication through the Issue mutation contract; consuming it SHALL still require the target's explicit input/step selection.

#### Scenario: Client submits a unified step document selection
- **WHEN** an authorized client validates multiple exact same-Project document selections with instruction/reference roles for one step
- **THEN** normalization retains those references and roles only for that step using existing Context contracts, without publishing new documents, inferring authority from their names or changing sibling inputs

#### Scenario: Document-guided assessment has no vocabulary enum
- **WHEN** a client attaches exact component/priority guidance documents and a bounded structural result schema without copied classification enums
- **THEN** authoring accepts that representation subject to ordinary compatibility/policy checks, performs no implicit prose-to-enum conversion and requires Reporter conditions/effects to be explicitly configured separately

#### Scenario: Project document is edited
- **WHEN** an operator publishes changed content through Project document management
- **THEN** the API returns an immutable exact reference and existing Issue/pipeline/Run selections remain unchanged until explicit selection and any required versioned publication

#### Scenario: A document read is denied
- **WHEN** the caller lacks current access or the selected exact content is unavailable
- **THEN** the API reports the safe reason without returning another document or treating the missing body as empty content

#### Scenario: Task documents exist in the same Project
- **WHEN** a client lists shared Project documents, opens a step document selector or uses a Project content endpoint after an Issue document is published
- **THEN** the Issue document is neither listed nor returned through those Project contracts and existing shared documents remain available under their own permissions

### Requirement: Explicit Work task Context is pinned independently of result data
The ordinary Context binding SHALL support an explicit `work_task` logical input selection. It SHALL resolve only the task Artifact of the authoritative admitted Work, freeze that exact reference in the existing Node Input/Context owners, and verify it against the original Work on restore and execution. It SHALL NOT require task metadata in a step's result/input schema, infer a task from a document name or instruction/reference role, or expose unselected Work Artifacts. Existing literal/projected Task bindings SHALL remain supported. Bindings and inputs without this selection SHALL preserve historical canonical bytes and replay identity. Common normalized validation SHALL reject native task-backed execution without its required Task Context before protected reads or dispatch.

#### Scenario: Operator explicitly connects the admitted task
- **WHEN** a step selects the Work task as Context alongside a bounded predecessor summary and independent Project documents
- **THEN** its invocation contains that original exact task and only the other declared inputs without widening its schema or inheriting other Work content

#### Scenario: Task Context is omitted or substituted
- **WHEN** a native task-backed step omits required Task Context, or restored input substitutes another task under the same Work
- **THEN** authoring rejects the omission before execution and recovery rejects substitution without changing the retained Work or starting a Job

### Requirement: REST exposes authorized Issue summaries for the Overview

The API SHALL provide an additive, bounded read of current summaries for an exact Project and Issue. Each item SHALL return its slot and presentation type, supported conclusion and fields, authorized resource references and exact original Run reference. Triage responses SHALL distinguish a recommendation from a confirmed change to Issue planning. A missing or inaccessible result SHALL use the established visibility and availability semantics. Reads SHALL use retained OctaCity data and perform no mutation, provider call or model invocation. The generated contract SHALL describe the supported variants and availability.

#### Scenario: A caller lacks access to one linked document

- **WHEN** a visible summary refers to a document the caller cannot read
- **THEN** the response contains neither that document's identity nor its title or link

#### Scenario: A triage result is accepted and the planning update conflicts

- **WHEN** the authorized caller loads the Overview
- **THEN** the API returns the assessment with a conflict outcome and does not claim that priority or size was applied
### Requirement: Issue document management preserves explicit owner scope
The API SHALL expose bounded Issue-scoped document metadata/history, independently authorized exact content reads and idempotent text creation/immutable-version publication. Each publication SHALL retain its exact Project/Issue owner, document/publication and Artifact identities, digest, encoded size and server-derived actor attribution. Clients SHALL NOT override the owner through request fields or obtain another Issue's document through guessed IDs, replay keys or Project document endpoints. Issue visibility/update rules SHALL govern the corresponding read/write operations, independently of shared Project document administration, and content authorization/retention checks SHALL precede body access. Body reads SHALL apply no-store; generic metadata, audit and receipt summaries SHALL exclude bodies.

Creation/publication SHALL make the document available in the owning Issue's Documents view without creating a Project catalog entry or transferring ownership. It SHALL NOT select snapshot inputs or start execution. Existing Project publications SHALL retain their owners and contracts; linking one to an Issue SHALL be a separate preconditioned operation. Closed generated contracts SHALL distinguish Issue-owned publications from linked Project sources and retain immutable versions under scoped replay.

#### Scenario: Client creates a document for one Issue
- **WHEN** an authorized client publishes bounded text through an Issue-scoped document command
- **THEN** its receipt identifies that Issue owner and exact immutable publication, the document is discoverable only through that Issue's document contract, and no Project document or execution is created

#### Scenario: A publication acknowledgement is lost
- **WHEN** the same authorized Issue-scoped publication is retried after a newer document version exists
- **THEN** the API returns the original receipt/publication without another version, owner change or disclosure across replay scopes

#### Scenario: Client substitutes the Issue owner
- **WHEN** a client reads, versions or selects an Issue document using another Issue's route or a forged owner/publication reference
- **THEN** the request is rejected before hidden metadata/content disclosure or a partial publication/material mutation

### Requirement: Issue classification management exposes typed values and applicability
The management API SHALL expose authorized current and historical effective Issue classification, selected Project definitions, safe field provenance and applicability/blocker information through bounded generated contracts. Manual classification edits and configured Factory application SHALL use existing Issue mutation authorization, source ownership, exact preconditions, scoped replay and audit rules. Field changes and their provenance SHALL commit atomically. The response SHALL distinguish accepted producer output from successful application to Issue fields; a conflict SHALL expose no private producer content.

The API SHALL advertise actual writable built-in/custom fields, exact Project types/values/bounds and supported operations for reuse by Issue editors and Flow authoring. Fixed classification-role setup, nested planning JSON, copied per-step enums and external provider write access SHALL NOT be prerequisites. Read-only detail/readiness SHALL start no tools, executions or provider writes.

Project property publication SHALL be the shared contract for supported types/choices/bounds, with dedicated built-in priority/component/type/size catalogs and direct custom-field identities. Administration SHALL remain distinct from Issue value editing. Clients SHALL discover authoritative current/pinned definitions without registering business roles or another schema. A single canonical contract SHALL replace superseded development representations.

#### Scenario: Client edits classification and loses the response
- **WHEN** an authorized preconditioned edit commits and its exact request is retried after a later Issue change
- **THEN** the original edit receipt is returned without another revision or replacing the later values

#### Scenario: Caller can read the Issue but not a private triage transcript
- **WHEN** it reads applied classification and reviews an Issue-snapshot execution
- **THEN** authorized field values and safe provenance remain available without exposing or requiring that transcript

### Requirement: Issue material management exposes exact authorized source selections
The API SHALL expose bounded current/historical Issue material metadata and preconditioned idempotent selection/replacement/removal through existing Issue authorization/history. Closed contracts SHALL distinguish same-Issue comments/documents from explicitly linked Project documents, retain exact owner/publication identities/digests and reject forged or cross-Issue data under the shared 32-entry bound. An ordinary Issue SHALL support an empty selection in the current format. Independent readers SHALL enforce source access, retention and no-store; Issue visibility alone grants no body access.

Snapshot review SHALL resolve permitted selected text on the server, enforce at most 1 MiB combined UTF-8 bytes and stricter consumer limits, distinguish required blockers from explicit optional omissions, and preserve selected inputs on replay. Issue/Project document publication and discussion endpoints SHALL remain usable independently of selection or execution. Selecting/removing a material SHALL neither delete source content, change its owner nor create a provider effect or Work.

#### Scenario: A material edit response is lost
- **WHEN** an exact authorized selection command is retried after another Issue edit
- **THEN** it returns its original receipt without another revision, body restoration or replacement of newer selections

#### Scenario: Source access is lost during preparation
- **WHEN** a required selected body becomes inaccessible or expires before admission commits
- **THEN** the request reports an actionable source-specific blocker without returning hidden content, using a newer document or admitting empty replacement text

### Requirement: Field-filling authoring exposes one selected-field contract
The API SHALL expose a bounded selection of writable Issue field identities and exact Project definitions for an ordinary agent result. The same selection SHALL derive the form schema, required/optional values and permitted server save set. Publication/result/application contracts SHALL retain the exact selection/form references and distinguish accepted analysis from pending/applied/conflicting save. No manually specified producer paths, destination mapping, duplicate schema definition, clear/import/merge operation or second endpoint family SHALL be required for field filling. Existing generic input/admission contracts SHALL retain their separate purpose.

#### Scenario: A client publishes a selected-field agent result
- **WHEN** an authorized client selects supported core/custom fields without supplying a separate result schema or mapping
- **THEN** the server derives their exact typed form and save set and applies only its accepted result through the common owner with scoped replay

#### Scenario: A client or model widens the write set
- **WHEN** a selection/result spoofs the Issue, form, producer, privileged/foreign target or an unselected field
- **THEN** validation/application rejects the write without a partial mutation or disclosure

### Requirement: Versioned Factory definition deletion

The REST API SHALL expose Project-owned deletion of Factory Flows and Configurations through the existing management authorization, strong current-version preconditions, scoped idempotency and audit/outbox contracts. Deletion SHALL hide current discovery and prevent new publication/admission without deleting immutable versions or existing Runs. A Flow referenced by a current Configuration SHALL reject deletion with a conflict. Wrong-Project identities SHALL not be deletable.

#### Scenario: Replay a confirmed deletion

- **WHEN** the same authorized deletion intent is retried after its acknowledgement was lost
- **THEN** the API SHALL return the original deletion receipt without a second audit/outbox mutation

#### Scenario: Deleted Flow cannot be reused through a retained reference

- **WHEN** a fresh admission selects an older Configuration containing a removed Flow, or a fresh Flow publication includes an exact removed subflow
- **THEN** the request SHALL fail without granting new-use authority, while exact historical reads and replays of previously accepted requests SHALL retain their original results

### Requirement: Factory dependency review distinguishes logical requirements from Run resolution
Existing Factory authoring/discovery and Run diagnostic contracts SHALL distinguish a published logical executor/command requirement from its admission-time concrete implementation. Authorized diagnostics SHALL expose bounded safe contract and resolved implementation identities for the selected Run without credentials or private process output. A compatible installation update SHALL require no client mutation of an unchanged published Flow/Configuration before admitting a new Run. Replay SHALL return the original resolution rather than current implementation metadata.

Existing validation/publication controls SHALL support preview and explicit adoption of incompatible contract transitions, with their schema, logical permission/resource and binding changes. Preview/read operations SHALL create no publication, Run, effective grant or provider effect. Normal authorization, current-version preconditions and scoped mutation replay SHALL remain required when the operator publishes the adopted draft; no separate dependency-update endpoint family or browser-side compatibility authority is required.

#### Scenario: Headless client starts after a compatible environment update
- **WHEN** the same authorized published Configuration is used for a new request after a compatible installation update
- **THEN** admission SHALL retain the new concrete implementation for that Run without a preceding Flow/Configuration replacement command, and historical request detail SHALL retain its own original implementation identities

#### Scenario: A client reviews an incompatible transition
- **WHEN** an authorized client requests current capability/validation information for a proposed contract-major or authority change
- **THEN** it SHALL receive safe exact changes and blockers for normal reviewed publication, without changing existing publications or executions
