## ADDED Requirements

### Requirement: The Delivery check plan selects repository execution environments

A Delivery Flow that selects Project-managed execution environments SHALL execute its required public and protected checks using the commands and compatible environments selected by the reviewed Project check plan. The same Delivery graph SHALL support repositories with different stacks. The plan SHALL retain matching commands, toolchain contracts, authority and acceptance criteria for baseline and candidate verification. Each verification execution SHALL use the verified dependency inputs for its own exact source when the reviewed plan permits dependency changes. Candidate and PR rework publication SHALL require independent review and mandatory verification for the exact accepted candidate under that plan. Historic Flow and Run bindings SHALL remain valid through their existing contracts.

#### Scenario: Two Projects use the same Delivery graph with different stacks

- **WHEN** one Project requires the OctaCity UI checks and another selects its own non-browser build and test commands
- **THEN** the same Delivery graph obtains each Project's approved environments and runs each declared check
- **AND** the non-browser Project is ready without OctaCity's Rust, pnpm or Chromium environment

#### Scenario: An operator replaces a verifier in a v16 Flow

- **WHEN** an operator replaces the Build for either verifier in a Flow resolved from the Project environments preset
- **THEN** the Flow retains the reviewed environment requirement for that step
- **AND** readiness observes the required environment even when the verifier is on a conditional branch
- **AND** Flow publication and new Run admission reject a Build whose exact Pipeline node lacks a compatible environment for the installed verifier

#### Scenario: A retained verifier relies on its installed command contract

- **WHEN** a conditional verifier in an earlier v16 Flow declares the Project environment requirement through its installed command
- **THEN** readiness checks that environment using the same installed command selection as fresh Run admission

#### Scenario: The candidate changes declared dependency inputs

- **WHEN** a candidate or PR rework changes a lockfile covered by the retained preparation contract
- **THEN** verification resolves and retains the candidate's approved dependency set against the same required check plan and toolchain
- **AND** evidence from the baseline or previous candidate cannot authorize publication of the changed candidate

#### Scenario: An earlier Delivery Flow or Run is opened after the rollout

- **WHEN** an operator uses a published Flow without Project-managed environments or retries a Run pinned to an earlier image
- **THEN** its existing configuration, manual limits and recorded evidence remain valid and execution uses the original binding rules
- **AND** adopting a new environment contract follows ordinary reviewed configuration publication for future Runs
