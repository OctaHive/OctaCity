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
results that authorize it. Recovery SHALL reconcile the branch update and
summary through the same receipt. Retry SHALL preserve other PR content and
record a pending summary if it has yet to be confirmed. Merge remains a human
operation in the forge.

#### Scenario: The PR head moves during rework

- **WHEN** another author changes the branch or preflight observes a closed, merged or retargeted PR
- **THEN** the action reports the precondition conflict and the authorized Run retains the verified candidate
- **AND** the original branch and PR remain under their current owner's control

#### Scenario: The provider applies the update but its response is lost

- **WHEN** a verified rework commit is published and either the ref update or managed summary is not acknowledged
- **THEN** recovery observes the exact candidate and existing PR before repeating any effect
- **AND** repeated attempts produce one PR update and recover the original receipt

#### Scenario: The PR closes concurrently with an acknowledged append

- **WHEN** the action verifies the branch append and observes that the forge closed or merged the PR
- **THEN** it retains the verified append and terminal PR state without presenting the PR as awaiting review

#### Scenario: Evidence expires before an observed update

- **WHEN** review, validation or write authority expires before a retry
- **THEN** exact observation can recover a provable earlier success within the existing recovery scope
- **AND** a new forge write requires fresh valid evidence and authority
