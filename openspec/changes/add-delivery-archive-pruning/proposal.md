## Why

Local Delivery archives grow with each image revision. Operators need to reclaim images used exclusively by completed or cancelled Runs while retaining the exact images needed by current configurations and recoverable Runs.

## What Changes

- Add a local stand command that previews eligible Delivery archives and removes their image files on explicit application.
- Derive eligibility from the installed configuration and a read-only inspection of the stopped stand's database. Leave archive receipts and all durable Run and configuration records in place.

## Capabilities

### New Capabilities

### Modified Capabilities

- `deployment/local-compose-stack`: Add explicit, reference-aware cleanup of retained Delivery archives.

## Impact

The local stand launcher, operator documentation, and disposable Docker and PostgreSQL test fixtures are affected. Ordinary startup, shutdown and Agent image restoration retain their existing behavior.
