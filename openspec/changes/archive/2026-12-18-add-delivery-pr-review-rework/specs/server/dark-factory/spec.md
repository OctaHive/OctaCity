## ADDED Requirements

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
