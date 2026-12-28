## ADDED Requirements

### Requirement: Operators can prune historical Delivery archives explicitly

The local stand SHALL provide a preview and explicit application of Delivery archive cleanup while the stand is stopped. Cleanup SHALL remove an archive image file only when its verified receipt identifies an image referenced exclusively by completed or cancelled Factory Runs and by neither a current configuration nor an active or recoverable Run. A stopped Run and a Run with active PR rework SHALL remain protected. Cleanup SHALL preserve archive receipts, Run history, published configurations, and Triage and Delivery settings. If archive identity, database ownership, Run state, or protected bindings cannot be established, the archive SHALL be retained.

#### Scenario: An operator previews a mixture of archives

- **WHEN** a stopped stand has images for current configurations, stopped Runs, and terminal historical Runs
- **THEN** the preview identifies only images exclusive to terminal historical Runs and reports their sizes
- **AND** all archive files remain available

#### Scenario: An operator applies a fresh cleanup

- **WHEN** the operator enables removal and a fresh inspection confirms an archive is eligible
- **THEN** the archive image file is removed while its receipt and durable Run records remain available
- **AND** the launcher starts no stand services or execution

#### Scenario: A reference cannot be classified

- **WHEN** a receipt is unsafe, a Job owner is unknown, or the database cannot be inspected consistently
- **THEN** the launcher preserves any archive that it cannot prove eligible
