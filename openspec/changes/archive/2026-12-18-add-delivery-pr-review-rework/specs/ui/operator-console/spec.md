## ADDED Requirements

### Requirement: The Issue card shows pull request monitoring and rework progress

The Issue PR card SHALL show its current observed head, observation time,
human review, required external checks and current continuation state. It
SHALL distinguish waiting for checks, waiting for human review, waiting for
manual merge, queued or active rework and blocked rework. It SHALL show the
safe rework reason, link to the original publication and identify the
corresponding follow-up Runs. When available, authorized users SHALL see the
verified commit and the reason a publication is blocked or still unconfirmed.

#### Scenario: A PR is waiting while the original Run is complete

- **WHEN** the PR is open and there is no eligible or active rework
- **THEN** the Issue shows the applicable waiting state alongside the completed Run

#### Scenario: A verified commit is appended to the PR

- **WHEN** a linked Run publishes a confirmed update and the Server observes the new head
- **THEN** the card links the same PR and the new Run and displays verification with the exact commit
- **AND** it keeps previous check history attributable to its original head

#### Scenario: A rework Run is blocked by a conflict or unavailable environment

- **WHEN** a retained safe diagnostic identifies a head conflict, an unavailable check environment or an exhausted rework limit
- **THEN** the Issue card shows that reason and the exact Run or PR observation that recorded it
