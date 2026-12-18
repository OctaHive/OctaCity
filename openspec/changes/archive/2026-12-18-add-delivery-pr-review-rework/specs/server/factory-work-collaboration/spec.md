## ADDED Requirements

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
