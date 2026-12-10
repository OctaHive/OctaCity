## Why

Delivery ends its first Run when it publishes a pull request. Responding to
human review or required GitHub checks currently takes a separate manual
implementation and verification cycle.

## What Changes

- Add an opt-in rework entry to a new version of the existing Delivery Flow.
  The Server periodically observes the published PR, human review and configured
  required checks while no Delivery slot or Agent is reserved for waiting.
- Start a linked rework Run from the exact current PR head when an authorized
  reviewer requests changes or a required test reports a confirmed failure.
  Reconcile repeated observations and admit at most one active rework Run per PR.
- Reuse Coder, independent review and required public and protected validation.
  Publish one new commit to the same PR branch after those gates pass and
  associate the verification results with that commit.
- Show the observed PR head, reason for rework, linked Runs and publication
  status on the Issue card. Surface infrastructure failures, head conflicts
  and exhausted rework limits with their recorded reasons.
- Keep previously published Flow versions and their Runs usable. PRs continue
  to merge through a human decision in GitHub.

## Capabilities

### New Capabilities

### Modified Capabilities

- `server/factory-work-collaboration` covers periodic PR observation, review and
  check provenance, and Issue-linked rework history.
- `server/factory-ticket-delivery-preset` covers the rework entry, retained
  validation inputs and bounded rework for the same PR.
- `server/dark-factory` covers the scoped, recoverable append to an existing
  review branch using the exact accepted candidate.
- `ui/operator-console` covers PR waiting, rework and blocked states with
  subject-bound verification details.

## Impact

The change extends the installed GitHub review reader, Server polling,
admission and publication, the Delivery preset and the existing Issue and Run
views. Tests cover provider responses, restart and retry, concurrent changes
to the PR head, pinned historical Runs and a full review-to-update journey.
