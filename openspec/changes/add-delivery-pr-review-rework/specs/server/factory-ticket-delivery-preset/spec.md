## ADDED Requirements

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

#### Scenario: GitHub passes checks while internal validation fails

- **WHEN** a required internal check is failed, incomplete or indeterminate on the rework candidate
- **THEN** the Run retains the specific cause and no candidate is published on that evidence
