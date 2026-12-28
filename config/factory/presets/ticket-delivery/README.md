# Ticket delivery Flow branches

## Issue snapshot example

Preset v9 is the current OctaCity-specific Issue-snapshot `ticket-delivery` release. Use v10 for other repositories. Resolve its exact
reference from the Project preset catalog through the resolver API. Select the
Project's published field-definition version and an explicit admission policy:

```json
{
  "issue_snapshot": {
    "definition_version": 1,
    "choice_thresholds": {"requirements_needed": "large"},
    "admission": {
      "priority": {"field": "priority", "values": {"blocker": 100, "high": 80, "medium": 50, "low": 20}},
      "risk": {"field": "risk", "values": {"low": "low", "medium": "medium", "high": "high", "critical": "critical"}},
      "allowed": {"work_kind": ["defect", "feature_request"]}
    }
  }
}
```

Use the actual active choice IDs in that Project. These mappings are reviewed
scheduling/risk policy, not another agent assessment or a per-step vocabulary.
The explicit type allowlist must be a nonempty subset of the release's supported
`defect`/`feature_request` routes; adding a Project type does not assign a route.

The example selects built-in priority, component, type (`work_kind`) and size,
existing dependency references, and ordinary properties `impact`, `risk`, `route`
and `repro`. `parameters-v1.json` owns these example selections and existing Flow
projections; none is a required classification role. Publish those definitions first.
The resolver derives the shared result/input types from that exact catalog;
operators do not copy its enums into each step. Each derived Flow schema must
fit the 64 KiB encoded schema limit. The limit covers concrete expansion of
the default selected fields even with 64 choices and 64-byte identifiers.
The schema entry, nesting and execution payload bounds apply independently.
The resolver names the rejected schema choice if a different expansion exceeds
the bound.
Configuration publication checks the complete canonical document against one
MiB. The candidate deliverable contract retains its independent 16 KiB bound.
No `accepted_predecessor`,
producing Flow/terminal/schema or triage Run is required. Passing a predecessor
alongside this mode is rejected. An eligible manually prepared Issue uses the
same contract as an Issue classified by any authorized triage implementation.

Project sizes are ordered from smallest to largest. `choice_thresholds.requirements_needed`
selects an active stable choice ID; it and every greater active size require
specification authoring. The resolver compiles that suffix as a bounded list
of choices evaluated by the ordinary
`requirements_needed` gate and freezes the exact input vocabulary. For
`xs, small, medium, large, xl`, threshold `large` includes both `large` and `xl`.
Renaming labels never infers a route, and subsequent Project reordering does not
change the published graph. Missing, unknown or retired thresholds report
`/issue_snapshot/choice_thresholds/requirements_needed`. Every resolution requires
an explicit threshold; there is no special three-size fallback. This uses the
common ordered-choice condition compiler and also supports non-Size choice fields.
Published Flows and Runs retain their original rules.

The frozen Issue supplies the reproduction decision and requirements summary.
Requirements approval uses Project priority IDs: the released example requests
human acceptance for component `api`, size `medium`/`large`, and priority
`blocker`/`high`. Review these literal policy choices in the resulting editable
Flow. Admission/scheduling scores remain separate from the canonical choice.
Requirements, protected tests, candidate review, verification and trusted PR
publication keep their ordinary owners and independently selected executors.

Resolution is read-only. It can return an editable Flow alone (`flow_only`) or a
disabled Configuration draft; publish and select exact versions explicitly.
Source intake and Reporter effects remain separate opt-ins. The default snapshot
selects no comment or document text. Add any required ordinary fields, explicit
materials/evidence and per-step projections through the generic Flow contract;
prose grants no evidence or approval authority. The generic Flow editor supports
Issue field/material selections and explicit admission mappings. Its **Start from
an example → Ticket delivery · OctaCity (v9)** action opens the ordinary Flow editor
immediately. Configure Project fields, admission, executors, commands and the
publication target in that editor. API resolution/publication remains available; see the
[operator walkthrough](../../../../docs/operations/factory-pipeline-authoring.md#author-ticket-delivery).
Choose `v3` when the intended input is an exact producer result.

Releases v3 and v4 add shared public-check and preparation-diagnostic
contracts. The implementation gate reads the check list and whether the report
declared a requirements defect. It carries the accepted Issue summary once
for downstream routing. The v4 specification gate also composes the accepted
summary and specification in a single contract, preserving its output and artifact
references. The catalog retains the original compiled templates and exact
digests of v1 and v2. The generic base Flow and standalone v1
requirements example retain their original schema catalogs. Existing preset
selections and published Flow references resolve in their original forms.

Release v5 adds closed reasons for missing pinned Octa source and failed API
export to the candidate verification report. Choose a verifier publishing the
v5 report contract. The stand retains the original candidate report for v1–v4.
Both report contracts expose only bounded codes and observations.

Release v6 keeps the v5 verifier. Its implementation assignment defines how to
classify Coder check failures for any compatible selected profile. Existing
presets and admitted Runs keep their original rules.

Release v7 lists `public-check-plan-v1.json` in its manifest. It freezes the
repository locator and required commands in the candidate verifier's input.
Select the OctaCity repository and the installed verifier with the v3
`factory.base.protected_validation_report` contract. The resolver requires the
visible, pinned repository definition, including the equivalent `.git` clone
URL. Ordinary Flow validation requires the full accepted candidate tree as the
verifier's source. New Flows reject repeated check class names and commands that
the installed unittest driver cannot run during configuration validation.
Narrow writable paths independently for Coder.

Release v8 expands the same `v7.json` manifest with the elapsed-time limit in
`baseline-result-budget-v1.json`. The release includes the adjusted template
in its content digest. The stand shares the verifier selection and task
instructions between v7 and v8. The `baseline_result` gate has 60 seconds to
route the saved baseline report. `tests_on_base` keeps its own command and
budget. Published Flows and admitted Runs retain their pinned limits.

Releases v9 and v10 use the same `server-gate-budget-v1.json` rule.
It extends deterministic gates with the one-second default to 60 seconds,
including `baseline_result` and `implementation_rework_entry`. Version v9
expands the OctaCity v7 manifest, while v10 expands the repository-neutral v6
manifest and uses the v6 verifier and task instructions. Server applies the rule
before it computes the release digest. Published Flows, accepted Runs and manual
Flow edits retain their own budgets.

The stand's `preset_contract_aliases` map in `factory-delivery-example.json`
shares the verifier and any `versioned_instructions` from a version declared
directly in `candidate_commands`. An alias has a single target. A target that
is itself an alias, a missing target, or a direct entry for the alias in either
settings section causes a configuration error. Existing examples with direct
version entries can omit `preset_contract_aliases`.
`repository_neutral_presets` lists compatible presets in preference order.
The installer checks this list after expanding aliases. It requires a nonempty
list of unique versions with a command in `candidate_commands`. Versions listed
in `octacity_presets` are reserved for that repository. Older examples without
`repository_neutral_presets` use the order of `candidate_commands`.

Coder reports its own relevant public checks in `public_checks`. In the
OctaCity-specific v7–v9, v13 and v15 presets, the candidate verifier runs
`python3 -m unittest tools.tests.test_factory_model_session tools.tests.test_factory_stand_flow`
on the captured candidate. It hides the protected inputs while running the
public command and uses the retained protected inventory for the independent
acceptance checks. Server binds the expected checks, report and candidate.
The installed driver supports `python3 -m unittest` with explicit Python module
or test names. Every target runs in its own process and must execute a test.
The installed driver reports startup and completion on a dedicated descriptor,
separate from stdout and stderr. It closes the descriptor to programs launched
by the tests. Test modules and the Python framework share an interpreter within
each invocation. Independent protected checks are still required for publication.

A load error, a failed test, a normal process exit without completion after
startup, or a target with zero executed tests prevents publication. Rework
receives the planned command and closed failure reasons in `validation_feedback`.
The verifier report retains the ordered outcome of every declared target.
If a later target times out or is killed by a signal, the class is indeterminate
and blocks publication. Results already recorded for other targets remain in
the report. A known plan mismatch is recorded from the signed invocation before
the verifier reads the protected inventory or runs checks. Test output and
tracebacks stay out of rework inputs. Missing or duplicate classes show their
configured identifiers. Unexpected classes show only their count. External CI
still runs full-checkout and release-harness checks.

Published Flows and admitted Runs retain their original verifier programs
and contracts. A changed verifier report schema gets a new immutable command
choice. The stand reads the plan from Server's build snapshot. The packaged
Server supplies the expanded installation schemas and their canonical digests,
including the original contracts for older verifiers. Setup reuses a repository
verifier only when its logical identity and invocation match the published
example and it implements the ordered plan with isolation and the required
per-target results. The verifier rejects incompatible invocations before
reading protected tests. An older pinned verifier that omits the required
target rows produces a specific stop reason in Run details.
To recover from a plan mismatch, close the affected Run, publish a Flow
with the compatible verifier, and update the Configuration for a new Run.

### Project environments and checks

Release v16 selects reviewed Project environments for both verifier commands.
The requirement is part of each verifier step in newly resolved v16 drafts.
Publishing a Flow or admitting a new Run checks the selected Build against
that requirement, including when a Project uses its own verifier implementation.
Release v17 also requires the same installed check plan, execution settings and
exact Build and Pipeline node for baseline and candidate verification. The
Project selects the plan. Readiness checks whether the installed pair can
still use the selected environment for a new Run. A confirmed source failure
can reach defect classification while protected tests remain indeterminate.
PR rework uses the original protected inventory and verifies its own exact
candidate before it can update the PR. The earlier presets retain their
prior contracts.
See [setup and transition](../../../../docs/operations/local-stand.md#project-managed-delivery-verification)
and [the Node.js configuration](../../../../docs/operations/factory.md#nodejs-verification-with-a-pinned-package).

## Retained v1 producer-result example

`v1.json` is an explicit accepted-producer-result example, while `v2.json` reads
the Issue independently. `setup-v1.json` declares their publication step, optional
command branch and existing incoming projections as configuration. Both compile
into ordinary editable Flows; the resolver has no business phase-name dispatch.
Discovery offers both input modes. Follow the catalog's opaque `next_cursor` to visit every
version; older identity cursors still skip all versions of that identity.
Existing published Flows,
Configurations and Runs are not upgraded in place. Their Incoming pipeline
completion controls and exact earlier-Run selections remain supported.

Opening an example in the ordinary UI editor derives its deliverable preferences
from visible installed capture scopes. Producer and validator both require at
least one added or updated file in any of those paths (`repository_changes`),
while retaining the example's exclusions. The selected executor's installed
capture scope remains authoritative. These defaults do not grant source access,
change published versions or replace the strict headless qualification policy.
Without qualified installed capture metadata, the sample policy remains for
explicit operator review.

Both versions compose the branches below and disable the optional test-authoring
queue. Review stage Profiles, installed command reports, the publication target,
step data, code selections, access requests and limits before ordinary Flow and
Configuration publication. The example selects no credential, activates no intake
and grants no access.

The reproduction command is optional. Leave it unselected for feature tickets:
the ordinary entry gate routes features onward. The Issue example does not
select reproduction proof: a scalar `reproduced` value must run the deeper check
as well. Independently qualified observation selection and proof-based gates remain
available through the common snapshot/evidence contract; prose or a field value
cannot substitute for those checks.
Without this command, a defect that still needs reproduction goes to the existing
operator review step; it cannot proceed directly to test authoring. Selecting an
installed reproduction command keeps the full observation branch below.

For specification authoring, allow Coder to write the selected specification
directories as well as the implementation directory. On the local stand, pass
each explicit scope using `--delivery-write-directory` (for example,
`openspec/changes`, `openspec/specs` and the intended implementation directory).
Attach those sources to the appropriate steps in the editor. A source added to
the Flow does not grant a step access to it.

API clients discover the immutable release in
`GET /api/v1/projects/{project_id}/factory-presets` and review it via the
catalog's `/resolve` operation. Set `flow_only: true` to get only the editable
Flow, or supply ordinary Configuration parameters to also review a disabled
Configuration. The resolver identifies missing and incompatible dependencies
by path; publication always uses the ordinary management commands. Source
intake and Reporter effects are explicit. A confirmed pull request is ready
for review and manual merge.

The installed publisher supplies the exact target and successful receipt
contract. Select the bundle and manifest independently in the publication
step's Context. A publication target appears in the editor when the
installation supplies a compatible receipt schema and its plugin and logical
credential profile are selectable in the Project. The draft requests the
target's configured adapter, hosts and credential profile. Review these
requests against the Project access policy before publishing. The example
binds both review and validation expiry. The earlier expiry closes new forge
writes while the original attempt can still observe an existing PR.

## Reproduction

`reproduction-v1.json` is an editable Flow manifest for the reproduction branch.
Resolve its parts relative to `config/factory` through the ordinary manifest
loader. The branch accepts `work_kind` and `reproducibility` through the ordinary
caller projection. Select them explicitly from the admitted Issue or an exact
accepted producer result. For a root Flow, use the corresponding pinned Incoming
schema instead of caller input. The default standalone branch uses the conservative
Issue routing policy and does not treat a `reproduced` scalar as proof.

Bind `reproduction` to the exact installed Tester command and review its
permissions and budget. Add its canonical `observation_contract.report_schema()`
under the `reproduction_report` schema choice and select that same report as
the command's primary outcome. The observation schema is reserved for
commands with an installed observation criterion. The command can read the original
Work task at `/octacity/protected/work-task`. Select any required code access
for this step. The installed command pins the symptom criterion and environment
and records bounded checks against the admitted subject.

By default an indeterminate report or a triage assessment that requires more
input leaves the Flow waiting for an operator at `review-reproduction`. Dismissing that step ends
the branch as `unresolved` without a Reporter effect. If the installed command
sets `stop_on_indeterminate`, the Flow stops at the command instead and retains
the report under the Build. An explicit retry uses the ordinary technical
retry contract.

Continue to size routing from `bypass` or `reproduced`. Only the latter carries
a new reproduction report. The existing triage predecessor binding excludes
review and missing-input outcomes. `cannot_reproduce` ends the branch before
any implementation work.

For optional external effects, use `reproduction-effects-v1.json` as the
`outcomes` selection of the ordinary result reporting composer for
`reproduction-result`. Choose an existing writer and replace the label
strings with the installation's existing managed labels when needed. Include
the exact reporting child and schemas in normal publication. The negative
finding requests adding the mapped `can't reproduce` label, removing the
managed `need reproduce` label and keeping the ticket open. The positive
finding only requests removing the managed label. Reporter preserves other
labels, and the accepted Flow result remains separate from delivery receipts.

## Requirements policy

`requirements-v1.json` loads an editable branch after the reviewed
reproduction decision. The caller binds `summary` and the retained
`priority_assessment` from the accepted triage handoff (`/assessment/priority_assessment`
in the triage preset). In a root Flow, replace the entry's caller binding with
the equivalent projection from the pinned incoming schema, or select those
fields from an explicit predecessor.
The task and implementation acceptance come from the admitted Work. Issue
admission and automatic intake wait for explicit ticket acceptance when the
triage Work only contains process-completion criteria.

`requirements_needed` prepares the accepted summary for `small` and
`medium`. `large` invokes the selected `specification_author` profile.
Configure its assignment to author an OpenSpec proposal, delta specifications,
design and tasks, and for a defect to record regression criteria. Qualify the installed independent verifier to check those files and
their coherence before it attests to the captured requirements. The shared
`specification_gate` checks the immutable capture and verifier evidence.
`specification_accepted` prepares the summary with the exact manifest and
bundle. Its Issue card links to those two artifacts while requirements are
still eligible for human review. The accepted code-review card links to the
exact Build report selected by the review profile. Both cards can be turned
off or edited through **Show on Issue** on the corresponding result. Link
visibility follows the ordinary Artifact and Build access checks. Invalid
evidence has a separate terminal.

The Run's step completions show the verified report digest, verification time
and freshness limit for the review and protected validation steps. Use the
digest to correlate each report with its exact execution.

The example policy requests human review for component `api`, sizes
`medium` and `large`, and triage priority at least 70. Edit the ordinary gate
rules for the Project. An empty rule list sends every valid ticket through
`automatic`. The queue priority remains independent. The selected rule and
retained requirements are pinned to the admitted Flow and the pending
`requirements_review` attempt.

Use the Run's operator controls to resume or abort the pending review.
The example allows 30 minutes for the operator response. Set the
HumanGate time budget to fit the Project's review process.
Resume freezes an Accepted Work Contract at `requirements_approved` using
the review attempt's original input. Unmatched tickets freeze at
`requirements_review_policy.automatic`. Abort selects `needs_correction`
and stops this branch before Tester. For updated ticket acceptance, admit
the updated Work through the requirements route again. A Flow composing
its own correction path can route refusal to its declared requirements
entry in a new workflow cycle. A changed specification or Work requires
a fresh review when the policy matches.

The compact branch uses the same acceptance policy after the deterministic capture check.
A Flow that needs an independent specification reviewer can compose the
existing review, review gate and candidate publication path from the base
Flow. When connecting protected test authoring, place the requirements nodes
in the same Flow and explicitly select the accepting record on each route.
The standalone `ready` terminal supports qualifying the requirements branch
before that downstream composition.

## Protected test preparation

Compose `protected-preparation-v1.json` after the requirements acceptance
routes. Include the base Flow's `protected_tests`, `implementation_entry`
and `implementation` nodes with their referenced schemas and policy.
The base `protected_tests` node selects the `development.ready` phase pool.
Configure a pool with that exact key before admission. Set its budget and
concurrency within the Flow admission limits, and map the queue fields
`severity` and `dependencies` from `/accepted/severity` and
`/accepted/dependencies` in the frozen step input. If this Flow should run
test authoring without a phase pool, remove the node's `pool` setting
explicitly before publication.
Connect each successful requirements route to `protected_tests` in the
same Flow. It reads the frozen Accepted Work Contract and publishes the
private inventory and a separate public coverage report. The test author reads
the Work task at `/octacity/protected/work-task` and the exact selected acceptance
at `/octacity/protected/work-acceptance`.

Install a qualified command in `protected_validation` for
`tests_on_base`. Set `observation_contract.requires_protected_tests`
to true and leave `stop_on_indeterminate` off so the graph can retain the
blocked outcome. Supply the exact author Profile, policy and inventory
contract under `inputs`. Select the canonical observation report as
`report` and as the command's sole output. Base observations omit
`capture_tool` and `facts`. Publish `baseline_report` using the
installed observation contract's `report_schema()`.

The signed baseline Job checks out the admitted Work revision, including
for Work with a later specification candidate. Its only private test inputs
are the selected inventory and the exact files it names. The command should
establish a working harness and complete applicable test coverage before
reporting whether the expected behavioral failure was observed. Conclusive
reports must include `test_classes` in the pinned policy order, with one
`class` and `outcome` per required class. `matched` requires a failed class
with no indeterminate classes. `not_matched` requires all classes to pass. Emit a
bounded indeterminate report for setup or coverage failures when the runner
can still report them. A technical Job failure stops the command through
ordinary execution handling.

An observed expected failure proceeds to `implementation`. A complete
passing baseline reaches `already_satisfied`. Inconclusive observations
reach `test_preparation_blocked`. These terminal routes end preparation
before implementation and publication. The Coder input includes requirements
and the public coverage classes. Only the trusted command receives the
selected test files. Install the exact referenced author in the same Project.
Set its policy's `transcript` to the name of the command's private transcript
Artifact and grant that exact output.
The original Build retains the bytes, and the immutable inventory pins its
reference separately from test files. Neither the baseline nor validation
mounts the transcript, and the public coverage report contains only class names
and the accepted contract identity.

## Candidate review and validation

Add `development-v1.json` and `agent-result-gates-v1.json` after protected
preparation. Include the base Flow's `implementation_rework_entry`, `review`,
`protected_validation`, `protected_validation_gate` and
`validation_classification` with their referenced schemas. Include `policies/public-deliverables.json` for the
shared capture and validation contract. Include `flows/base-flow/gate-programs.json`
for the common review and validation-classification decision rules. Each
agent-result gate binds those rules to its own evidence precondition, which
checks the freshness and candidate identity of the qualified Build report.
For Codex, include `implementation-capture-gate-v1.json`. Select
`codex-run-result` as the primary report and declare the trusted capture
observation as `candidate_facts` with the `candidate_capture_facts` schema.
The gate verifies that the report and the exact capture are fresh for the same
execution. It forwards the frozen accepted summary and pauses for requirements
review when the agent reports a possible defect in the requirements.
Set the writable profile's `candidate_capture_tool` to the exact trusted
producer accepted for incoming candidates. This selection contributes to the
immutable Codex task identity. The profile's independently
installed capture and signed write paths apply to both initial implementation
and rework.

An installation using `observations` and independent `execution_facts` can
instead include the base Flow's `implementation_result_gate` and its schema.

Configure a separate read-only review Profile. Review gets the accepted
requirements and the current candidate. Validation starts after the review
gate accepts and uses that same candidate with the inventory selected from
the original test author. Include applicable repository checks as required
classes in the installed test policy. Have the installed validation
command run the selected repository checks against the candidate and report
a result for each class. The gate requires a complete passing report.

The Coder result includes `public_checks`, an array of the project's public
commands and their observed `exit_code`. Zero means success, a positive value
means failure, and `-1` means the required command could not run. The capture
gate permits review only for a nonempty array of zero exits. Candidate defects
return to implementation. In v6 and v7 a failed `public_checks` row can carry
`blocker_reason: baseline_failure` when the same required command fails for the
same reason on the original base in the same environment, or
`environment_failure` when an observed environment problem prevents a reliable
result. Keep that command's actual exit code and a short, redacted diagnostic.
Only a failed row can block because of its reason. These blockers and absent,
empty or unavailable checks end at `implementation_checks_unavailable` before
review or rework. The Run summary highlights a confirmed baseline failure and
shows its command, exit code and any public diagnostic.
For a confirmed baseline failure, Run details return `baseline_failure` in
`public_check_failures` with a null `command_status` and no `preparation_failure`.
If the same result also records a check that could not run reliably, Run details
retain the environment status alongside both check observations.
`node-completions` exposes the same explanation in `check_diagnostics` and
returns the retained `public_result` under its pinned `output_schema`. Both
diagnostic views use the recorded exit code and blocker reason. A command that
could not start is an environment failure. The reason remains available even
when the command text cannot be shown.
The model must inspect the project's commands, fix failures within its approved
scope and rerun tests and applicable build/type/lint checks before submitting.
This report records the developer's checks; independent review and protected
validation remain mandatory for acceptance. A successful model turn alone is
insufficient. Existing base failures must be reproduced and reported, never
silently marked successful.
The installed writable Coder captures an unchanged snapshot too: a missing
dependency can prevent checks before the first source edit. This preserves the
ordinary result and trusted capture facts, so `exit_code: -1` reaches the blocked
gate instead of failing with an empty-change capture error. No artificial edit
is required. Path, byte and secret checks still apply to capture; an unchanged
snapshot does not establish acceptance or bypass review and protected validation.
On rework, a verified zero-byte incremental patch can accompany the cumulative
deliverable from the original base. The Build record retains that patch with its
exact content digest and size so subsequent gates can inspect the new check result.
Issue artifacts accept the zero-byte output. The review card explains that there
were no further edits and offers the candidate bundle for inspection against the
original base.

Review changes and confirmed implementation defects converge on the same
rework edge. Its `max_repeats` defaults to four: the initial implementation
and four replacements allow five complete implementation/review attempts.
Candidate public-check failures, review changes and protected-validation defects consume
the same replacement allowance. The replacement gets the original accepted requirements, public
coverage scope, exact prior candidate and a bounded list of remediation items.
In PR rework, `pr_remediation` retains the notes collected from the pull
request and `remediation` contains the findings from the latest Delivery
step. The Agent restores the previous candidate tree while keeping the PR
head as the replacement commit's parent.
For a review failure it contains the review findings and `public_feedback`
references to the exact public review and prior implementation reports, including
when there are no written findings. The Reviewer records failed or unavailable
public checks in `public_check_failures`: the command, actual exit code (`-1`
when unavailable), and a diagnostic of at most 2048 UTF-8 bytes identifying the
test, public file location or missing dependency. It retains these details even
for base failures with an empty `findings` array. The optional field allows old
reports to remain readable; missing historical diagnostics are not invented.
There are at most 32 entries. Credentials, environment values, private paths,
source excerpts, raw logs and stack traces are excluded. These public inputs
never include the protected inventory or source. For a validation failure it
contains the classifier's remediation based on public class outcomes.
Each replacement repeats review and
validation with the original protected inventory.

Delivery v14 enables conditional PR updates for repository-neutral Flows.
Delivery v15 enables them with OctaCity's repository check plan. Select an
installed publisher supporting conditional branch updates and enable the PR continuation policy
when publishing the new Flow. Ordinary Delivery and prior Run contracts
remain pinned to their published versions. The verified follow-up appends one
commit to the original branch. If the verification comment is pending, the Run
finishes with its branch receipt and the Server reconciles the comment
separately. An adapter with Delivery protocol v3 can recover the original comment
after the PR closes or receives another commit. See the
[trusted GitHub publisher contract](../../../../server/infrastructure/octacity-github/README.md#conditional-review-branch-update).

The repeat bound belongs to the Flow transition, not to the installed runtime.
In the editor open **Flow settings → Control transitions**, find
`implementation_rework_entry → implementation`, and set **Maximum repeats**.
Four means five total implementation attempts; two means three. The Flow's
admission repeat ceiling must allow the selected value. The full preset's total
node-attempt budget is 128, covering the additional review and validation nodes;
this is independent of the five implementation passes. Use the budget calculator
or review the total allowance after increasing repeats. Manual budget ceilings
remain authoritative and can stop the Run before its repeat allowance is used.
Workspace
`resources.disk_bytes` and aggregate result-byte limits remain editable through
the Flow and step access settings; changing repeats does not rewrite these
manual limits. Saved Runs keep their original graph and ceilings.


Unavailable public checks stop automatic development with a blocked result.
When public checks are available but the Reviewer is uncertain, human review
can approve the exact candidate for protected validation, request changes, or
close the Run. Indeterminate protected validation and exhausted rework wait in
close-only operator gates with the retained diagnostic input. These close-only
gates cannot authorize another automated rework or publication. The Run command
form allows the operator reason for a pinned operator binding even when the
Run summary contains no human-review description by reading the exact action's
server eligibility. A recorded response disables further submissions for that
attempt and shows that execution is awaiting its owner, including after reopening the card.
The node selector remains available for other active or retryable steps. Returning
to a recorded attempt keeps its response controls disabled.
A binding alone never establishes that a response is still eligible; REST also
checks the exact attempt and Run version. Requirements and test defects end the automatic
branch for an explicit correction cycle. `verified_candidate` is the
successful completion of this branch.

## Pull request publication

To continue from validation to publication, add `pull-request-v1.json`.
Remove the previous
`protected_validation_gate.passed` transition to `verified_candidate`
and its unused terminal in the composed draft before publishing the Flow.
The branch prepares metadata only after validation passes.

Bind `prepare_pull_request` to a reviewed DevOps Profile. The step
gets the original task, accepted summary, review and validated revision.
Its result contains a title and public summary. Give this profile only
the access needed to produce that result. The title must contain text;
the summary may contain multiple paragraphs. Delivery validates both
before contacting the forge.

In `publish_pull_request`, select the exact installed trusted action
and target policy in place of the example references. Include both the
trusted action identity from the step's binding and the provider plugin
identity from the selected policy in the step, Flow and admission access
requests. The same reference suffices if both identities match. Allow
the policy's credential profile and network hosts in the enclosing
ceilings and request them on the trusted action, with no grant on the
DevOps step. The action gets the accepted revision, its original bundle
and manifest, the review and validation deadlines and the prepared metadata.
Before a new forge write, it verifies that the retained review passed and
every class in the protected validation report passed for the same candidate.
The installed target policy controls the repository, target branch and draft mode.

Install the Delivery action with the `published` outcome from this
branch and its exact `pull_request_receipt` schema. Set `review_links`
to `github` on the installed Delivery policy entry, alongside `draft`
and `input_directory`. Use a pinned GitHub repository with its
canonical HTTPS clone URL.
GitHub.com uses `api.github.com` with `github.com`; an Enterprise
installation uses the same HTTPS origin for the API and clone URL.
Installation verifies and pins the browser route for that repository.
The publisher resolves the numeric identity confirmed by the adapter
against that route. A policy change requires a new pinned reference in
the Flow.

The `delivered_for_review` terminal retains the receipt, exact published
head and review URL. A provider conflict, permanent rejection, invalid
review metadata, or an expired validation window without an observed
PR ends at `publication_blocked` with the corresponding reason.
Open the Run overview to read the saved reason. New verified Reviewer reports
have a separate 15-minute validity window measured from Job completion and
bounded by Artifact retention. Publication checks both the saved review cutoff
and the independent protected validation cutoff.
Ticket status changes require a separate
Reporter action. Merge takes place manually in the forge under its
branch policy, including for a production target.

If a publication response is lost, Delivery looks up the original
operation before making another write. If that lookup is unavailable,
the next reconciliation resumes the same recorded attempt. Review
expiry blocks new forge writes. Within the attempt's original deadline
and the current claim, a read-only lookup can still recover the
already-created PR.
