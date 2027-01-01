# Factory Ticket Delivery Preset Specification

## Purpose

Defines the supported post-triage ticket pipeline from conditional reproduction and OpenSpec authoring through isolated test preparation, implementation, independent review, validation and pull request publication for manual merge.

## Requirements

### Requirement: Tester settings are reusable across isolated steps

Test authoring and optional verification analysis SHALL support the same exact
Tester AI profile. Each step SHALL select its installed execution mode and
access request independently. A shared profile ceiling SHALL NOT implicitly
grant another step's tools, credentials, source or Context. Installed mode
qualification and immutable Build bindings SHALL remain authoritative. Existing
published fixed-profile bindings SHALL retain their original identities.

#### Scenario: One profile prepares tests and analyzes CI

- **WHEN** the author and analysis steps select one reusable Tester profile and different installed modes
- **THEN** each isolated invocation retains that profile and only its own reviewed inputs and access, while Factory dispatches mandatory CI independently

#### Scenario: A shared model does not confer verification capability

- **WHEN** authoring and analysis use the same model but different qualified Build configurations
- **THEN** Console offers only the installed analysis execution for reading CI results and the author cannot bypass the protected-check verdict

#### Scenario: A previous fixed profile is recovered

- **WHEN** an earlier published Flow references a fixed-profile Tester invocation
- **THEN** recovery preserves its exact profile, Build, digest and permission contract without rewriting it to the new reusable profile

#### Scenario: Switching modes retains incompatible access

- **WHEN** a reusable Tester step changes its execution mode and retains tools, credentials or other access outside the selected installed mode
- **THEN** publication rejects the incompatible request, Console points to manual step access, and changing the mode does not silently remove permissions

### Requirement: Development consumes a frozen Issue snapshot

The Issue can be prepared by any selected-field agent step, including CI analysis, or by authorized manual editing. Delivery SHALL require neither a manual producer-result-to-Issue map nor the identity of that writer.

An explicit Issue execution request or separately enabled downstream intake SHALL obtain its implementation requirements, selected ordinary Project properties and classification from the canonical Issue and freeze them in a distinct Work and Run for the same Project and Issue. Its declared input contract SHALL also be able to consume explicitly selected same-Issue comments, exact Issue-owned document publications and separately linked exact Project document publications as bounded supplementary task context. Admission SHALL verify current authority, required field/definition compatibility, material availability, requirements applicability, supported dependency/evidence claims and the repository subject. It SHALL retain the exact Issue revision, classification provenance, property definitions, selected material bytes/source and owner/publication identities/digests, evidence identities and input-contract/policy versions. A producing triage Flow/version, terminal, outcome schema or Run SHALL NOT be a required consumer binding. A valid authorized manual assessment or a different triage implementation SHALL satisfy the same field contract without a fabricated predecessor.

Free-text conclusions, Issue cards, external labels and Reporter receipts SHALL NOT confer admission or verification authority. Missing, stale, incompatible, inaccessible or policy-ineligible data SHALL block admission with a reason. Repeated automatic observations SHALL preserve stable input identity; a field edit SHALL NOT create another cycle after admission. Explicit producer-result input SHALL remain a current supported mode independently of Issue snapshots, without requiring superseded wire formats.

#### Scenario: Accepted ticket enters delivery once
- **WHEN** an enabled downstream input repeatedly observes an Issue whose current classification satisfies its snapshot contract
- **THEN** one Work/Run freezes the reviewed Issue data without rerunning triage or requiring a producing Run selector

#### Scenario: An operator explicitly starts delivery
- **WHEN** an authorized operator reviews a compatible current Issue and its delivery target
- **THEN** admission freezes the selected requirements and classification without enabling automatic intake or requiring external Reporter delivery

#### Scenario: A human prepares the Issue
- **WHEN** valid manually attributed classification satisfies the target's current field and evidence requirements
- **THEN** delivery can start without any triage Run while configured human requirements acceptance and verification remain mandatory

#### Scenario: The ticket changed after triage
- **WHEN** the reviewed requirements or selected classification changes before final admission
- **THEN** the request reports a conflict or prerequisite failure and does not silently combine old requirements with new classification

#### Scenario: Label is added without an accepted result
- **WHEN** an Issue matches a delivery selection label but lacks required current classification, acceptance or evidence
- **THEN** no implementation is admitted and the missing prerequisite is visible

#### Scenario: Supplementary text changes after delivery admission
- **WHEN** a new comment or document publication appears after delivery froze its explicitly selected materials
- **THEN** delivery retains the original selected text and source identities without importing the new discussion, changing requirements mid-Run or creating another automatic cycle

### Requirement: Unresolved defects receive one deeper reproduction stage

When an explicit Reporter action is configured on the accepted triage outcome, the triage stage SHALL request the mapped existing label `need reproduce` through its configured reporting policy when classification accepts a defect with `not_reproduced`, `unknown` or `needs_research` preliminary reproducibility. This triage effect SHALL be independent of downstream delivery activation or admission. The delivery pipeline SHALL NOT add `need reproduce`. Defects requiring missing input SHALL remain paused until input is supplied. Delivery SHALL use the reproduction assessment and authorized applicable evidence frozen from the Issue snapshot to run one deeper reproduction stage before size routing for unresolved defects; reproduced defects and features SHALL bypass it. This stage SHALL retain the reproduction checks and observed outcome against the admitted subject. A completed `cannot_reproduce` outcome SHALL end delivery with the ticket open. When configured, an explicit Reporter action SHALL request adding `can't reproduce` and removing the managed `need reproduce` label. A reproduced outcome SHALL continue and request removal of the managed `need reproduce` label when configured. Reporter SHALL preserve unrelated labels. Pending, failed and confirmed external delivery SHALL be distinguishable from the accepted local outcome.

Timeouts, missing dependencies, unavailable environments and insufficient information SHALL pause or technically fail the affected stage without asserting `cannot_reproduce`. The pipeline SHALL NOT repeatedly re-admit the same unresolved ticket after termination.

#### Scenario: Triage marks an unresolved defect while delivery is disabled
- **WHEN** triage accepts an unresolved defect classification with an explicit Reporter action and the downstream delivery pipeline is disabled
- **THEN** triage requests the `need reproduce` label through its Reporter policy without admitting a delivery execution

#### Scenario: Defect is still not reproducible
- **WHEN** deeper reproduction checks complete without observing the reported symptom and the declared Reporter effects are configured
- **THEN** its retained outcome is `cannot_reproduce`, Reporter requests the configured label changes, the ticket stays open and no test authoring, implementation or PR publication starts

#### Scenario: Deeper reproduction succeeds
- **WHEN** the deeper reproduction stage observes the defect
- **THEN** delivery continues to size routing with its reproduction evidence and requests removal of the managed label if configured

#### Scenario: Reproduction environment is unavailable
- **WHEN** the reproduction stage cannot prepare its required environment
- **THEN** the failure remains unresolved, no `can't reproduce` effect is requested and implementation does not start

#### Scenario: Feature or already reproduced defect enters
- **WHEN** the admitted Issue snapshot identifies a feature or a defect with independently applicable reproduction evidence
- **THEN** delivery goes directly to size routing without another reproduction invocation

### Requirement: Issue size selects conditional OpenSpec authoring

The pipeline SHALL use the size frozen in its Issue snapshot and route sizes at or above its explicitly selected specification threshold through an isolated OpenSpec authoring invocation producing a coherent proposal, delta specifications, design and implementation tasks before test authoring. The retained requirements artifact set SHALL be the input to subsequent stages and part of the delivered candidate. Sizes below the selected threshold SHALL proceed to test authoring using an immutable Accepted Work Contract derived from the ticket's explicit expected behavior and frozen Issue classification, after any configured human requirements acceptance. Triage process-completion criteria SHALL NOT substitute for implementation acceptance. Missing expected behavior or unresolved material requirements SHALL pause the ticket rather than invent acceptance criteria. Human requirements acceptance SHALL follow the pinned component/size/priority policy for either branch. No additional independent AI specification-review invocation SHALL be required by this pipeline.

#### Scenario: Large feature or defect needs specifications
- **WHEN** size routing receives a ticket at or above its published threshold (including `large` under the original default policy)
- **THEN** OpenSpec artifacts are prepared and retained before tests or implementation use those exact requirements

#### Scenario: Non-large ticket has sufficient expected behavior
- **WHEN** size routing receives a below-threshold ticket with explicit implementation acceptance
- **THEN** test authoring starts without an OpenSpec authoring invocation

#### Scenario: Triage succeeded without implementation acceptance
- **WHEN** the only acceptance document describes completion of triage and the ticket supplies no usable expected behavior
- **THEN** delivery pauses for requirements input and does not reuse that document to certify implementation

#### Scenario: Size changes after delivery starts
- **WHEN** the Issue receives a new size after its Work has been admitted
- **THEN** that execution retains its original requirements branch and a new deliberate request is needed to use the changed classification

### Requirement: Verification tests are prepared in an isolated invocation before implementation

The pipeline SHALL create acceptance or regression tests from the frozen requirements and base revision in a separate agent invocation before implementation starts. Test source, assertions and author transcript SHALL be retained as an immutable protected bundle inaccessible to the implementation invocation. Implementation SHALL receive the requirements and a public test-scope summary. For behavior changes, test authoring SHALL demonstrate an expected behavioral failure on the base; an environment or harness failure SHALL NOT establish that result. Already satisfied acceptance SHALL produce a visible no-change outcome rather than fabricate a defect. Implementation SHALL still follow developer-visible Red/Green TDD for its own changes.

#### Scenario: Tests precede the fix
- **WHEN** a defect reaches test authoring
- **THEN** a protected regression test demonstrates the missing behavior on the base before the independent implementation invocation is dispatched

#### Scenario: Implementer attempts to inspect acceptance tests
- **WHEN** the implementation invocation requests protected test content or author transcript
- **THEN** its declared artifact and workspace access denies that read while requirements remain available

### Requirement: Operators can attach additional protected verification through Console

The test step SHALL accept additional verification inputs from uploaded files or a directory, or from selected paths in an additional Project repository. Console SHALL allow an operator to select Octafile tasks or shell entrypoints and set the Tester assignment separately. Preparation SHALL retain exact input bytes, repository revision when applicable, relative paths and executable selections together with the Tester-authored suite before the baseline run. Only explicitly selected entrypoints SHALL run, with fixtures available inside the isolated verification workspace.

#### Scenario: A supplementary test repository changes during implementation
- **WHEN** an operator has selected additional verification from a Project repository and that repository changes after test preparation
- **THEN** post-review verification executes the original retained files and configured entrypoints along with the Tester-authored tests

### Requirement: Implementation review and validation use the same candidate

The pipeline SHALL execute implementation or defect correction, capture its exact candidate, run one independent code-review invocation, and then validate that candidate with the previously retained protected bundle and required repository checks. The reviewer SHALL receive the candidate and requirements without the implementation transcript. A successful review SHALL NOT replace test execution. Required test failures or review findings SHALL prevent delivery and return bounded findings to implementation within a configured rework limit, defaulting to one rework cycle. A changed candidate SHALL receive a fresh review and validation; the original protected bundle SHALL remain fixed unless an explicit requirements or test correction starts a new preparation cycle. Exhaustion or indeterminate outcomes SHALL pause with findings. Protected assertions SHALL NOT leak through implementation remediation.

#### Scenario: Candidate passes review and acceptance tests
- **WHEN** the captured candidate receives a successful independent review and passes the prepared tests and required repository checks
- **THEN** that exact candidate becomes eligible for PR delivery

#### Scenario: Optional Tester analysis cannot skip mandatory checks
- **WHEN** the operator attaches a scoped Tester invocation to the post-review verification Build
- **THEN** Factory starts and retains the mandatory runner result before dispatching Tester, even if Tester never requests execution
- **AND** the downstream validation gate uses the runner's verified verdict for the exact candidate, regardless of a positive AI conclusion
- **AND** failed, missing, timed-out or skipped required checks cannot authorize delivery

#### Scenario: Repository test suite reports no executable tests or cannot load candidate modules
- **WHEN** any required repository test target collects no tests, skips all its tests, cannot load from the candidate, or exits after startup without completing its test run
- **THEN** the verifier records a failed check and retains the declared command and a bounded reason for rework
- **AND** it receives the installed test driver's execution status separately from test output and keeps logs and tracebacks out of the rework inputs

#### Scenario: A required repository target times out or exits on a signal
- **WHEN** a required repository target times out or its process ends on a signal
- **THEN** the verifier records the target as indeterminate and prevents publication
- **AND** it retains each declared target and its individual observation, including results recorded before the interruption

#### Scenario: Installed verifier does not match the repository check plan
- **WHEN** the installed verifier cannot implement the required plan frozen by the Flow
- **THEN** the candidate is ineligible for publication and the Run retains the configuration mismatch for the operator even if the installed verifier expects different protected entrypoints
- **AND** the close-only decision explains that a corrected Flow is used by a new Run

#### Scenario: Repository checks lack isolation or required target reporting
- **WHEN** the verifier configuration omits isolation or cannot report every required repository target
- **THEN** Server refuses to prepare a new Build for a repository check plan with a pinned command that omits isolation, and Run details explains the refusal
- **AND** the verifier rejects an incompatible invocation before reading the protected inventory or executing checks
- **AND** a retained report with missing or empty required target results stops the Run with a specific safe diagnostic and cannot satisfy the pinned report contract
- **AND** the same diagnostic applies to a report selected as evidence, including when other expected check classes are missing or repeated

#### Scenario: An advertised repository-specific preset lacks its installed verifier
- **WHEN** a clean OctaCity installation finds the repository-specific Delivery release in Server's preset catalog but lacks a verifier matching the command identity, managed major version and exact report schema reference, including its digest
- **THEN** setup reports the required verifier and report before publishing the Flow or Configuration
- **AND** the packaged Server supplies the expanded installation schemas and canonical digests from its build revision, including candidate capture, protected test handoff and PR receipts

#### Scenario: An installed repository verifier omits required target results
- **WHEN** an installed verifier advertises the expected report schema but its selected command omits per-target results required by the repository check plan
- **THEN** setup registers a compatible verifier and retains the original command for pinned Flows and Runs
- **AND** setup qualifies the same logical command identity and major used by Flow publication
- **AND** readiness verifies the selected output metadata, report paths and protected entrypoints of the installed command
- **AND** readiness and publication use the managed tool alias, and dispatch and readiness qualify the installed verifier through the same invocation reader
- **AND** setup reserves aliases owned by a different logical declaration across Build and runner revisions, including historical declarations and changes within the same major
- **AND** setup preserves an existing Project capability when either the command alias or its policy alias is already in use for that capability

#### Scenario: Several commands advertise the managed verifier contract
- **WHEN** Server advertises more than one command matching the managed identity, major and exact report schema
- **THEN** readiness and publication both require an unambiguous selection from that Server projection
- **AND** reinstallation retains the previous exact bindings and advertises one current command for the managed contract

#### Scenario: Review requests a fix or a prepared test fails
- **WHEN** review or validation identifies a change within the remaining rework budget
- **THEN** implementation receives bounded findings, and the replacement candidate repeats review and validation before delivery

#### Scenario: Rework is exhausted
- **WHEN** another correction is required after the configured rework limit
- **THEN** execution pauses with retained findings and no PR publication

### Requirement: Successful delivery ends with a pull request for manual merge

The pipeline SHALL select a DevOps AI-agent invocation for Delivery using the existing trusted PR publication capability. DevOps SHALL prepare the public PR metadata. The scoped trusted Delivery action SHALL perform forge writes, observe the exact result and retain the receipt. Confirmation SHALL NOT require another AI invocation. Only the candidate that passed review and validation SHALL be published. Successful publication SHALL end the pipeline with `delivered_for_review`, the PR reference and publication receipt. A human SHALL perform any later merge in the forge, including into production branches. This pipeline SHALL NOT invoke merge, enable forge auto-merge or add an in-pipeline approval that subsequently triggers merge. Existing publication-only Delivery commands and receipts SHALL remain compatible. The server MAY opt in to a separate acknowledgment of a successful forge write.

Recovery SHALL reuse the original publication identity and PR after an unknown response. Review or validation expiry SHALL prevent another forge write. An exact read-only recovery SHALL remain possible within the original attempt deadline and current claim. Publication failure or conflict SHALL remain visible without claiming successful delivery. A changed candidate SHALL require fresh review and validation before publication. AI invocations, including DevOps, SHALL NOT receive direct forge-write credentials. Reporting SHALL distinguish delivered-for-review from merged code and SHALL NOT claim merge or complete the ticket solely because a PR was published. Observing a later manual merge SHALL NOT be required to finish this pipeline.

#### Scenario: Successful pipeline publishes the accepted candidate
- **WHEN** the exact candidate passed review and validation and its configured publication is authorized
- **THEN** the trusted Delivery action publishes and observes one PR using the prepared metadata, and the pipeline ends with `delivered_for_review` and a link for manual merge

#### Scenario: Publication response is lost
- **WHEN** the provider created the PR but its response was lost
- **THEN** recovery within the original attempt observes and returns the original PR, even if the review has expired, without another publication identity or any merge operation
- **AND** a temporarily empty read after a potentially applied PR write SHALL NOT authorize repeating that write
- **AND** an unfinished publication predating durable write reservations SHALL resume by observation on upgrade if there is no retained receipt
- **AND** the runtime SHALL reject a candidate publication executor that has no Run write journal. The owner SHALL reuse the loaded Run snapshot for an admitted attempt's observation. The publication action SHALL use it for review proofs during initial observation, recovery and settlement after expiry or cancellation
- **AND** the current owner SHALL reserve the write durably before dispatch. The earlier of the attempt and lease deadlines SHALL bound both the existing reservation lookup and reservation creation, including connection acquisition and lock waits. Expired reservation SHALL withhold dispatch. The owner SHALL still hold the lease under the Run lock when reserving or releasing the write. When PostgreSQL lacks disconnect polling, both reservation operations SHALL use the Run transaction's local lock timeout
- **AND** failure to acquire a connection for reservation creation or a confirmed rollback of that reservation SHALL establish that the caller did not dispatch POST. If the lease expires before the caller can record the result, the next owner SHALL recover by checking the journal. With neither a reservation nor other evidence of a dispatched write, an empty provider observation after evidence expiry SHALL report `validation_expired` on Flows with a configured rejection outcome. Older Flows without that outcome SHALL keep read-only recovery. A retained reservation SHALL authorize only observation, including when a prior SQL result was unknown
- **AND** a confirmed failure before the PR write SHALL release the exact reservation atomically with its configured rejection or with its recovery checkpoint and any provider cooldown. A checkpoint with unknown write state SHALL NOT release a reservation. A replacement owner with a retained reservation may only observe the original intent
- **AND** a local candidate proof rejection during staging, including a confirmed digest or byte mismatch in a retained bundle or manifest, SHALL establish that the PR write was not dispatched and SHALL settle without another provider read. The frozen rejection schema SHALL determine whether the Flow can represent the reason
- **AND** a missing storage generation identifier SHALL keep input verification retryable because the stored bytes have not been compared
- **AND** failure to create, write, sync, or persist an input in the staging directory SHALL retain the directory failure and proof that no PR write was dispatched. The same proof SHALL accompany an excess over the lower of the configured output budget and the server's combined artifact-read limit. A later confirmed preparation failure SHALL refine an earlier timeout with confirmed no-write state, including timeout while reading the PR before dispatch. A retained acknowledgment or uncertain write SHALL still require read-back
- **AND** a timed-out initial read with a verified absence of a write reservation SHALL retain its phase and confirmed no-write state
- **AND** if the follow-up read finds a closed PR, conflict or provider rejection after a confirmed pre-dispatch refusal, the configured rejection SHALL settle with the same exact reservation release. A retained Flow without a matching outcome SHALL record the confirmed refusal with its recovery checkpoint
- **AND** artifact preparation, including queued or blocked disk writes, SHALL leave time to record a failure under the current lease. Adapters using the acknowledgment window SHALL also leave settlement time inside the attempt. Legacy adapters may use the manual attempt window for preparation. Under a live lease, positive proof that dispatch never began may settle after the attempt deadline. Expired preparation SHALL NOT dispatch the adapter. A running disk write SHALL count against the worker's staging capacity until it ends. The same publication SHALL wait within its preparation deadline without holding another slot or starting a concurrent write. A retry SHALL reuse exact verified staged inputs without rewriting them. A pipe failure before the complete request frame is sent SHALL count as a confirmed failure before the write
- **AND** a timeout in PR creation or update SHALL NOT count as a confirmed failure before the write
- **AND** if evidence expires during a read-only cooldown and the next read finds no PR, a publication with confirmed pre-write state SHALL return `validation_expired` when the Flow declares that rejection outcome. A cooldown during the read after a write was refused at expiry SHALL retain the same pre-write proof

#### Scenario: An acknowledged publication still awaits a receipt
- **WHEN** the server receives a write acknowledgment before the original attempt deadline
- **THEN** it retains that acknowledgment before resuming read-only confirmation, including when adapter teardown crashes, times out or violates output bounds and when a replacement worker resumes the attempt
- **AND** after recording a new acknowledgment, the owner SHALL attempt one read-only confirmation under a successor claim for that exact Run without waiting for unrelated Runs in the batch. The follow-up SHALL fit the original attempt and claim windows. Contention, a temporarily unavailable read or a provider cooldown SHALL leave the durable recovery path available
- **AND** one deadline SHALL bound successor acquisition, reads and settlement. Both confirmation paths SHALL finish from the Flow step result without re-reading the Run for accounting. Acquiring the successor SHALL skip a locked Run. PostgreSQL SHALL return the connection to the pool after a successful rollback of a claim conflict. Settlement SHALL recheck expiry under the Run lock. Only read-back is authorized by this claim, and a regular pass SHALL be able to replace it after loss of the reply or worker restart. The observer SHALL verify its exact claim before read-back or recording failure, even when the Run version stays the same. Releasing a failed continuation SHALL never release a replacement claim
- **AND** confirmation resumed by a regular worker SHALL use the earlier of the original attempt deadline and its current lease expiry to load the Run, observe the PR and settle its receipt or permanent observation failure. PostgreSQL SHALL check the attempt and lease deadlines against its clock under the Run lock, reuse connections after successful rollback of a transition conflict, and bound the lifetime of an abandoned confirmation's database locks. If PostgreSQL cannot detect a disconnected client during a lock wait, the fallback lock timeout SHALL apply only within the Run transaction and preserve a stricter operator setting
- **AND** if the attempt expires first, the worker SHALL attempt to yield its exact still-current lease while retaining the acknowledgment. It SHALL skip the release if the pool or the Run rows are busy and bound waits for relation locks locally in the release transaction. An unreadable attempt deadline SHALL leave neighboring claims eligible in the same batch. Both immediate and resumed confirmation SHALL record permanent failures through ordinary Flow failure handling
- **AND** a later worker may settle the original operation's stop after the attempt deadline. PostgreSQL SHALL verify the replacement lease under the Run lock before reading the transition history and again before commit, retaining the acknowledgment if the lease expired while awaiting settlement
- **AND** PostgreSQL SHALL reject an already expired confirmation lease before querying acknowledged attempts for a receipt or failure
- **AND** the host SHALL request a separate write acknowledgment only from adapters declaring `write_acknowledgment`. For these adapters, the initial publication budget SHALL reserve time for adapter shutdown, acknowledgment settlement and the configured Factory poll interval within the original attempt deadline. Settlement SHALL still fit the current lease. An adapter returning a complete initial receipt keeps its existing operation window bounded by the manual step, host, lease and evidence deadlines. Cleanup grace is separate from that working window
- **AND** the host SHALL force-stop a legacy initial publication at the earliest authority deadline. Cooperative cancellation SHALL end at the same deadline. Subsequent grace SHALL be limited to reaping the stopped process group and draining its output
- **AND** a legacy adapter's initial PR read and read-back SHALL have the full remaining operation window bounded by the manual step, host and current lease limits. The host SHALL apply the same hard stop at the end of read authority
- **AND** reinstalling the same adapter executable and configuration SHALL preserve an installed Delivery protocol v3 or v4 manifest without write acknowledgment
- **AND** negotiated recovery diagnostics SHALL preserve positive proof that a PR write was never attempted even if the adapter returns complete receipts. A failure after an attempted POST or PATCH SHALL retain the write reservation and allow only observation
- **AND** when the initial publication cannot fit the confirmation window, Delivery SHALL withhold dispatch and report that reason separately from a provider response timeout
- **AND** when a later attempt to send within the same node receives a write acknowledgment, that evidence SHALL supersede an earlier pre-send confirmation-window refusal in current diagnostics
- **AND** Delivery SHALL bound the time spent reading the optional PR number after receiving successful creation headers. If the number is available within that budget, it SHALL be retained for numbered confirmation. A slow, empty, unreadable or interrupted response body SHALL preserve the status-based acknowledgment
- **AND** a complete correlated acknowledgment remains eligible when the host detects interruption immediately after reading the frame or receives it during shutdown. An incomplete frame or an ordinary receipt cannot supply this evidence
- **AND** a temporarily unavailable read remains eligible for retry. The server honors `Retry-After` in seconds or HTTP-date form within the original attempt deadline, and the first known timeout phase refines an earlier generic wait
- **AND** a 404 for the retained PR number SHALL keep confirmation pending within the original attempt deadline, including when the live branch points to a different revision
- **AND** read-only confirmation SHALL accept the exact PR after a human changes its title or description, preserving the edited metadata. Delivery protocol v4 SHALL use the retained PR identity and verify its original scope even after the description marker is removed. Legacy adapters and confirmations without a retained identity SHALL continue to require the marker
- **AND** a PR that closes without merging before confirmation follows the configured publication conflict outcome, including a numbered PR whose head ref was deleted. A numbered externally merged PR can confirm its exact retained head after deletion or recreation of the ref. An open PR still requires its exact live branch

#### Scenario: PR targets production
- **WHEN** the trusted Delivery action publishes the accepted candidate to a PR targeting a production branch
- **THEN** the pipeline ends with delivery for review, merge remains a human forge operation and no pipeline merge approval is requested

#### Scenario: Publication is blocked
- **WHEN** existing Delivery target policy or provider authority prevents publication
- **THEN** the publication failure or conflict is visible and the ticket is not reported as delivered or merged

### Requirement: Ticket delivery is authorable through the ordinary Factory editor

An authorized operator SHALL assemble ticket delivery from an empty ordinary Flow graph, publish an exact version and select it in a Configuration with pinned launch/access policies. Common editor choices SHALL support selected steps, accepted inputs, conditions/gates, Reporter actions and publication. The configured template SHALL bind direct Project fields and existing applicability/evidence checks without mandatory classification roles or a producer Run. It SHALL resolve through common template/parameter mechanisms to the same editable validated Flow. Unsupported/missing bindings SHALL have actionable readiness diagnostics. Automatic intake, effects and human approvals SHALL follow explicit configuration. Superseded development templates and request formats SHALL be replaced, not maintained through specialized editors or fallback branches.

#### Scenario: An operator builds the flow from an empty graph

- **WHEN** an authorized operator assembles ticket delivery from **Add pipeline** and publishes the Flow and Configuration
- **THEN** the operator can start an eligible Issue manually using the same runtime and validation as the optional preset while automatic intake remains disabled

#### Scenario: A required execution binding is unavailable

- **WHEN** a step needs protected-test execution or trusted publication that the selected installation cannot supply
- **THEN** the common review identifies the blocked step and capability before the pipeline is considered executable

#### Scenario: Operator replaces the triage pipeline
- **WHEN** another authorized classification process prepares the same Issue field contract
- **THEN** the delivery Flow remains usable without changing its input binding to name the replacement producer


#### Scenario: Operator opens the snapshot delivery example on an ordinary stand
- **WHEN** an operator selects the configured Delivery example and reviews direct Project-field, snapshot admission, executor, command and publication choices in the Console
- **THEN** the example resolves into an editable Flow that can be published with a Configuration entirely through UI, without API-prepared pipeline state, a triage Run selection or hand-written JSON

#### Scenario: Independent review inspects an isolated candidate
- **WHEN** a model reviews a verified candidate with an explicitly selected code scope
- **THEN** it receives a bounded verified change summary restricted to whole files visible in that scope, with an explicit completeness flag, while binary bundles and raw capture manifests remain private controller inputs

### Requirement: Accepted delivery results can appear on the Issue

An operator SHALL be able to enable concise cards on accepted specification, review and publication outcomes through the existing Issue outcome presentation. Cards SHALL show a short conclusion, authorized typed links to retained specification or review resources and the exact original Run. Confirmed publication SHALL expose a descriptive PR link derived from the authorized retained Delivery receipt. Arbitrary model URLs, pending publication and failed delivery SHALL NOT produce a confirmed PR link. Protected assertions, private transcripts and internal identifiers SHALL remain outside the card. Run diagnostics SHALL show the execution path, safe input summaries, pending requirements acceptance, review and validation evidence and publication status. A technical stop or wait SHALL identify the affected step and retained reason without presenting an unverified outcome as accepted.

#### Scenario: Work has retained specifications and review before publication

- **WHEN** accepted specification and review outcomes are configured for display while publication is pending
- **THEN** the Issue shows the authorized specification and review links and no confirmed PR link

#### Scenario: The original PR is recovered after a lost response

- **WHEN** trusted Delivery records a confirmed receipt for the original operation
- **THEN** the enabled publication card links to that exact PR and states that it was published for manual merge

### Requirement: Every AI stage has its declared role and isolated invocation

The example graph SHALL assign the Tester responsibility to deeper defect reproduction and test authoring, Coder to implementation and independent review, DevOps to Delivery and Analytic to requirements/specification authoring. Factory SHALL dispatch the mandatory protected verification Build independently of AI tool calls. Operators MAY attach a separate Tester invocation for analysis and authorized diagnostics after the runner result is retained. Pass/fail SHALL rely on the trusted runner's deterministic reports in both configurations. Each agent stage SHALL pin a compatible Project Role/Profile and its own isolated invocation, even when stages share a role or profile. The assignment and expected result SHALL be set on the step independently of reusable Profile instructions and skills. Compatible existing roles SHALL be selectable regardless of their display names. Role names SHALL NOT dispatch runtime code or grant input access. The Coder review invocation SHALL remain independent of implementation and SHALL NOT inherit its private transcript.

#### Scenario: Stages select the configured AI agents
- **WHEN** reproduction, specification, test authoring, implementation, review, test execution and Delivery are dispatched
- **THEN** their retained invocations identify the exact selected stage Profiles and independent step assignments and contexts

#### Scenario: Tester describes a failed run as successful
- **WHEN** the Tester execution summary claims success but a required prepared test failed or did not execute
- **THEN** validation remains unsuccessful and no delivery acceptance is granted

### Requirement: Stage data visibility is independently configurable

Each stage SHALL declare its own code resource and scope, Work task selection, selected accepted predecessor fields, exact Project documents or extra Artifacts, and tool-access scope. The system SHALL retain step state and accepted results in the existing Factory owners. Transitions SHALL convey control independently of data projection. The pipeline's available repositories SHALL convey no checkout without a step binding. Source visibility SHALL support no source, selected revision-bound fragments or an explicitly allowed workspace according to stage needs. The system SHALL retain the resolved input manifest per invocation and enforce it at artifact, filesystem and tool boundaries. A control edge, shared role or access granted to another stage SHALL NOT imply inherited data access. The implementation and code-review invocations SHALL NOT receive protected acceptance tests or their author's transcript. Validation SHALL distinguish the protected inputs mounted by its trusted test runner from data exposed to the Tester reasoning invocation; black-box Tester execution SHALL operate without source when configured. Missing required selected data SHALL stop its consumer without broadening access.

#### Scenario: Same-role stages receive different inputs
- **WHEN** Tester reproduction has selected source fragments and Tester validation is configured with only an endpoint, plan and reports
- **THEN** each receives only its own input selections and validation cannot read source through undeclared files or tools

#### Scenario: Configuration file is selected for one stage
- **WHEN** an operator selects an extra immutable configuration file for Analytic but not for Coder review
- **THEN** only the Analytic invocation receives it unless review independently selects the file

### Requirement: Stage permissions are isolated and enforced at execution

Invocation and permission isolation SHALL be a required deliverable of this pipeline. Each stage SHALL execute with its own enforced workspace/Artifact access, read/write paths, tools/commands, child-process, network and credential grants. Stages sharing a role SHALL NOT inherit each other's private workspace, session, environment or secret access. Omitting data from a prompt or Context Manifest SHALL NOT substitute for enforcement at the actual access boundary. The system SHALL use and, where needed, extend existing runtime enforcement; a backend unable to enforce a required restriction SHALL block dispatch without falling back to broader permissions.

The independent reviewer SHALL have read-only access to the selected candidate; allowed report-output paths SHALL remain separate. Test execution SHALL use isolated temporary/output paths without mutating the retained candidate or protected test bundle. Only implementation SHALL write its allowed implementation paths. Requirements and test authors SHALL write their selected owned deliverables. DevOps SHALL supply metadata to a separately scoped trusted publication action without forge-write credentials or merge authority.

#### Scenario: Review attempts to change code
- **WHEN** the Coder review invocation attempts to write a selected candidate file
- **THEN** execution denies the write while still permitting its declared review-report output

#### Scenario: Invocation attempts to reuse another stage's authority
- **WHEN** an invocation requests another stage's private workspace, protected Artifact, credential or undeclared network/tool access
- **THEN** the actual execution boundary denies that access even if both invocations share a role

#### Scenario: Required isolation cannot be enforced
- **WHEN** the selected execution backend cannot enforce a required stage restriction
- **THEN** the stage is not dispatched with wider permissions and the missing isolation capability is reported

### Requirement: Human acceptance follows requirements policy

The pipeline SHALL support pinned requirements-acceptance rules combining component, size and priority from the admitted Issue snapshot. Matching rules SHALL request human acceptance of the exact prepared specification or Accepted Work Contract before test authoring; unmatched tickets SHALL continue automatically. Priority SHALL use the retained effective Issue priority under the pinned input mapping without a second agent assessment. Classification source attribution SHALL not by itself satisfy an independent human requirements-acceptance rule. A pending or rejected acceptance SHALL NOT permit downstream stages. A correction SHALL follow the declared requirements route and require acceptance of the new version when the rule applies.

Acceptance SHALL bind the authorized actor, exact requirements or contract digest, policy and current gate attempt. Changed requirements SHALL NOT reuse a previous approval for the changed version. Existing human-gate authorization, durable responses and recovery SHALL own these decisions; AI agents SHALL NOT approve themselves. Pending and decided gates SHALL be visible through Console and headless diagnostics. This requirements gate SHALL NOT grant merge authority.

#### Scenario: Ticket matches human requirements acceptance
- **WHEN** its retained component, size and priority match a configured rule and Analytic has prepared the specification
- **THEN** execution waits for human acceptance of that exact result before creating tests, and rejection does not start implementation

#### Scenario: Ticket does not match a requirements rule
- **WHEN** its frozen requirements are ready and no configured human-acceptance rule matches
- **THEN** the Tester authoring stage starts without a human acceptance request

#### Scenario: Requirements change after approval
- **WHEN** requirements change after human approval
- **THEN** the prior approval cannot authorize that changed version and the applicable gate requests a fresh decision

### Requirement: Delivery specification threshold is explicit and immutable
The Delivery template SHALL expose a configured specification threshold using the common finite-choice condition mechanism, defaulting its field selection to the Project size catalog. The selected threshold and greater active choices SHALL route through specification authoring; lower choices SHALL use the Accepted Work Contract. The reviewed field/order/IDs SHALL compile to ordinary gate rules without a known node alias or field name in shared resolution code. Later catalog edits SHALL NOT reroute a published graph or admitted Run. Unknown/inactive thresholds or a missing required selection SHALL have field-specific diagnostics. No implicit three-size fallback or old-template compatibility path SHALL be required.

#### Scenario: Threshold routes custom sizes and survives catalog reordering
- **WHEN** a Project orders `xs`, `s`, `m`, `l`, `xl` and Delivery is published with threshold `l`
- **THEN** `l` and `xl` require specifications, `xs`, `s`, `m` use explicit acceptance, and later Project reordering leaves those published routes unchanged

### Requirement: Delivery templates configure business behavior through common primitives
Field aliases, allowed types, claim/value-to-observation checks, thresholds, human approval rules and executor requirements SHALL be explicitly selected template/Flow configuration. Shared authoring/runtime SHALL NOT assign Delivery behavior from its name, a fixed node key or a globally bound Issue role. The existing gate, accepted-data, trusted validation and publication owners SHALL enforce the configured path without another workflow/policy engine.

#### Scenario: An operator changes field and step names
- **WHEN** it binds Project fields with different names, renames nodes/outcomes and reviews the configured branches
- **THEN** the same common mechanisms publish and execute those configured field/input/condition selections while isolated tests, exact candidate review and mandatory trusted validation/publication inputs remain enforced

### Requirement: Delivery reuses compatible environments without template republishing
Delivery SHALL use the common admission-time execution dependency resolution. A compatible installed environment fix, including CA or UI tooling repair within its selected contract and source prerequisites, SHALL serve a new Run of the same published Delivery Flow/Configuration without profile/command reselection or loss of Issue classification. Every admitted Run SHALL retain its own concrete implementations, protected-test isolation and exact validation/publication evidence. Incompatible contract/authority changes SHALL use the ordinary reviewed dependency-update path, not a Delivery-specific upgrade algorithm or a new execution kind.

#### Scenario: Delivery is retried as a new execution after an environment repair
- **WHEN** an operator installs a compatible verification-environment fix and deliberately starts another execution for an already classified Issue through the same published Configuration
- **THEN** the new Run SHALL resolve the repaired implementation without pipeline editing or rerunning triage, while retrying the earlier Run SHALL retain its earlier resolved environment

### Requirement: Pull request rework uses a separate Run in the same Delivery Flow

The new Delivery Flow version SHALL expose an opt-in rework entry for an
eligible pull request signal. Admission SHALL create a distinct Work and Run
for the same Issue and PR, retaining the original publication lineage and
freezing the current head, accepted requirements, protected test references,
required checks and bounded remediation evidence. Initial Delivery and
previously published Flow versions SHALL retain their original admission and
publication behavior.

The Server SHALL admit at most one active rework Run per PR. A repeated
observation, competing poller or restart after admission SHALL recover the
same accepted rework operation. The configured per-PR rework limit SHALL
bound automatic rounds across commits. Exhaustion SHALL retain the pending
reason for operator inspection.

#### Scenario: Human review and a test failure arrive for the same head

- **WHEN** both reasons are eligible in a reconciled observation before admission
- **THEN** one follow-up Run receives both reasons and links to the original Run and PR
- **AND** reasons observed after its inputs were frozen remain eligible for reconciliation without changing the existing Run

#### Scenario: A poll repeats after restart or races another poller

- **WHEN** two observations refer to an already accepted rework operation
- **THEN** both resolve to one Work and Run
- **AND** a distinct signal arriving while a Run is active remains pending under the original head until it can be reassessed

#### Scenario: The original Flow lacks the rework entry

- **WHEN** a PR was produced by a Flow version that lacks an enabled continuation policy
- **THEN** its original Run and results remain readable with their original contract

### Requirement: A corrected pull request commit repeats independent verification

The rework Run SHALL apply bounded review findings and public check summaries
to the retained PR head. It SHALL require a fresh independent review and
successful required repository and protected checks on the exact new
candidate before publication. It SHALL reuse the admitted protected test
contract and acceptance lineage. A missing or incompatible required input or
failed verification SHALL block publication and produce a safe diagnostic.
Remediation inputs SHALL exclude protected source and private output.

#### Scenario: A reported test failure is fixed

- **WHEN** Coder submits a candidate whose parent is the reviewed PR head
- **THEN** the new candidate receives independent review and the same required public and protected validation
- **AND** successful publication returns to polling for the new head without leaving a waiting Run open

#### Scenario: The Run loses its lease before publishing the rework

- **WHEN** an earlier owner observed the PR but lost its lease before dispatching the update
- **THEN** the hosted publisher SHALL check the exact attempt and current lease after candidate preparation and reject dispatch by the earlier owner
- **AND** a hosted branch update SHALL require Run admission. PostgreSQL SHALL retain the admission before the bounded transfer and hold the Run lock until the complete adapter command frame has been flushed. Provider response waiting SHALL occur outside the Run lock. A cancellation committed before admission SHALL prevent dispatch
- **AND** if the sending transaction disconnects, its committed admission SHALL prevent cancellation, lease replacement and transitions under the original claim through the original lease expiry unless the exact handoff has been settled. After acquiring the Run locks for a batch, claim selection SHALL check active handoffs once for the locked batch. The store SHALL check the attempt and lease deadlines before every poll of the transfer, including when a write becomes ready at expiry. Manual execution and evidence deadlines SHALL still bound hosted dispatch
- **AND** custom publishers SHALL opt in to rework with a separate command handoff. An initial-publication implementation SHALL NOT run its provider operation under the rework Run lock by default
- **AND** offline restoration SHALL clear a retained handoff in the same transaction that invalidates its restored Run claim
- **AND** a later authorized owner MAY observe the same operation before attempting an update against the original expected head

#### Scenario: GitHub passes checks while internal validation fails

- **WHEN** a required internal check is failed, incomplete or indeterminate on the rework candidate
- **THEN** the Run retains the specific cause and no candidate is published on that evidence
