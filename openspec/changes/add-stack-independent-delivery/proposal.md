## Why

Delivery's local installer builds its repository guest on OctaCity's Rust and browser verification image, even for repositories with a different stack. Restarting an existing stand also imports historical Delivery images into both Agent caches, which can exhaust disk space before installation completes.

## What Changes

- Let reviewed Project configuration select each Delivery check's commands, execution environment and dependency preparation contract. Use the same Delivery Flow across stacks, with OctaCity's own toolchain selected by its repository configuration.
- Prepare only the environments and dependency sets required by executable steps. Fetch from approved sources, verify exact content and reuse authorized cached results across equivalent requests.
- Retain exact environment and dependency provenance for baseline, candidate and PR rework verification. A change to a dependency input requires its own qualified preparation and verification.
- Preserve existing Flow, Configuration and Run bindings. Restore an older exact image when execution needs it and keep historical archives available for that recovery.
- Expose a specific preparation failure through existing readiness and Run diagnostics. Keep required checks and publication gated on trusted evidence.

## Capabilities

### New Capabilities

### Modified Capabilities

- `server/dark-factory` defines Project-selected environment preparation, verified cache reuse and exact Run recovery.
- `server/factory-ticket-delivery-preset` binds Delivery verification to the Project's check environments across baseline, candidates and PR rework.
- `deployment/local-compose-stack` changes local installation and restoration to materialize Delivery images on demand while retaining historical archives and configurations.

## Impact

The change extends the existing Project configuration, Factory admission and Build preparation, plus the local Delivery installer and Agent image restoration. It reuses existing trusted verification and diagnostic surfaces. It introduces no new workflow engine or provider-specific integration. Existing published versions and saved Runs remain usable. Acceptance uses disposable environments with different stacks and covers cache recovery, changed dependency inputs and historical runs.
