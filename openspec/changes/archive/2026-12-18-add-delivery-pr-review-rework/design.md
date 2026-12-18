## Context

The Delivery preset ends at `delivered_for_review`. A retained publication
receipt can establish an Issue's exact PR association. The GitHub review
reader already normalizes PR metadata and paginated checks for an exact head.
Its inspection path is passive. Delivery publication currently creates the head
branch under an absent-ref lease and recovers an unknown result through
observation.

## Goals / Non-Goals

**Goals**

- Reuse Issue review associations, the Server's polling and durable admission
  infrastructure, and the existing Delivery execution and validation stages.
- Keep evidence, authorization and external effects bound to the exact PR head
  through polling, admission, verification, publication and crash recovery.

**Non-Goals**

- Manual merge, PR draft state and branch protection remain owned by GitHub.
  The first release handles GitHub PRs published under the configured Delivery
  policy in the same repository.
- A new provider, webhook ingestion and review-thread resolution are outside
  this change.

## Decisions

### Monitor the retained PR outside the Run

Enable the continuation through a published Delivery Configuration and
its selected Flow version. Enroll a monitor from the trusted publication
receipt under the configured Project, repository, PR identity, head branch,
read grant and continuation policy. Recover interrupted registration from the
same receipt. Pin identity and policy and check current read and admission
authority on reconciliation. A manually attached link remains available to the
reader, while automatic monitoring requires a confirmed Delivery receipt.

Use the existing Server background worker and scheduling primitives. Persist
the due time, observation position and processed trigger identities. Claim
due monitors in bounded batches under a recoverable lease. Share the review
reader and its budgets, then apply the continuation policy in a separate
Server operation. Use configured polling intervals, provider backoff and
bounded pagination so a busy repository cannot block other monitors.
Keeping the original Run open with a waiting node would place the wait inside
Factory scheduling and complicate accounting for the finished publication.

### Reconcile reviews and checks against the current head

Use the verified repository, PR identity and exact observed head for all
reads. Normalize submitted human change requests with stable review identities
and bounded authorized findings. The continuation policy selects reviewers
with current authority and matches required checks by configured producer and
check identity. For GitHub Actions, collect the check pages and then read each
referenced suite's jobs once within the same deadline. Verify the exact check
ID and job name on the relevant PR head. Retain the confirmed run and job
ordering as evidence when the check read has no corresponding verdict.
Select the latest confirmed workflow run before selecting the latest
attempt of the required job. A partial retry keeps the previous results for
jobs that did not rerun. Require checks or review events to carry the
relevant head. Reject duplicate provider records and treat incomplete
coverage as unknown.
A failure without enough evidence to classify a code defect is visible as a
diagnostic. Free-text comments and raw logs stay reference data and confer no
execution authority.

Accept and persist a rework intent with the exact current head, issue and
publication lineage, retained requirements and protected test references,
required checks and bounded evidence identities. Reuse the durable Work
admission boundary and a uniqueness constraint on the active Run per
repository and PR. Claiming eligible signals and recording the admission
intent must be atomic, or replay through one durable intent. Repeated polls,
concurrent workers and unknown admission responses recover the same Run.
One frozen input can combine review and check signals. Choose a bounded batch
across both kinds before taking more notes from an event. An authorized signal
without usable prose still takes one slot in the executable contract. Select
the contract from the original Run's pinned Configuration before grouping
signals. Legacy v1 admission continues to use the original trigger set without
review text. Unselected and
later signals are considered against the current head and policy after the
active Run resolves. Count automated rounds against the configured PR rework ceiling
across commits. Follow the ordinary scheduler for actual Runs.

### Keep the rework entry in Delivery

Add a dedicated input and route to the existing Coder, independent review and
verifier stages. The PR head is the sole parent of the new commit, including
after an internal Coder correction. The Agent restores the verified prior
candidate tree for that correction and keeps the original Work revision as
the capture parent. Coder receives both the original PR notes and the latest
internal findings. The original publication and requirements remain the
lineage and acceptance boundary.
Resolve the exact retained protected test handoff and verifier version for the
new candidate, using ordinary compatibility and visibility checks. Bind the
v2 Context and historical producer selection to the inventory frozen at
admission. Check the historical inventory and every protected file against
the pinned size and digest. Recheck retention after recovery and keep transient storage failures
retryable. Missing, corrupt or expired material blocks publication and
appears with its cause, including after a failed Build or during evidence
recovery. Retain the accepted Build and its available usage with that cause.
Use actual evidence retention when observing an accepted Build after the
dispatch deadline. Observe active Builds without loading protected inputs.
Retain an ordinary failure when input recovery fails and keep the usage and
expiry cause when a successful Build's report is observed too late. Classify
confirmed loss of the pinned v2 inventory at context preparation and keep
transient storage failures retryable. Reuse the
fenced candidate during Job compilation and share one verified input proof
between signed Job comparison and report qualification during observation.
Before capture preparation reads the historical manifest, match the selected
artifact against the original publication reference frozen at admission.
Pass bounded review findings and public check summaries to Coder, and keep
protected source and output under the verifier's existing isolation and access
grants. GitHub CI supplies remediation evidence. Fresh internal evidence on
the new candidate supplies publication authority.

### Append to the existing PR through the trusted publisher

Use a versioned update operation on the scoped Delivery publisher. Freeze the
repository, PR, branch, expected remote head, exact candidate, publication
policy and fresh review and verification records in its intent. Verify that
the candidate is exactly one Git commit with the expected head as its sole
parent. Check the original PR and branch immediately before publishing and
guard the ref update with an exact expected-head precondition. Update only the
original branch and require fast-forward ancestry.

Record a stable operation identity and the observed publication receipt. On
retry, first establish whether the same PR already contains the intended
update. A lost response after a successful update recovers the receipt through
the exact committed facts. An unproven concurrent head change yields a conflict.
Keep the verified candidate available via the Run's existing artifact policy.
Project the newest confirmed receipt through the existing Issue review view.
Keep receipt evidence, external CI and merge status separate in that view.
Record the confirmed branch update separately from its managed verification
summary. A summary retry uses the same publication identity and proof and is
limited to content the publisher owns. If the forge reports closure or merge
concurrent with a successful append, record both facts and stop monitoring.

## Risks / Trade-offs

- Provider limits can delay status updates. Bound polls and honor retry
  guidance while retaining the last known observation and its age.
- CI can report the same failure across successive commits. Use a configured
  per-PR rework limit and make exhaustion visible.
- A person can move, merge or close a PR during rework. Fence publication by
  the original PR, open state and expected head. Keep results available when
  that fence fails.

## Migration Plan

Deploy additive storage and protocol support. Publish the compatible Delivery
Flow and explicitly enable monitoring for its Configuration. Existing Flow
versions and Runs retain their original publication behavior and records.
Disabling the continuation policy suspends monitoring and new admissions.
Retained observations, Run history and confirmed receipts remain readable
under existing access rules.
