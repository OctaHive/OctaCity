## Context

Delivery archives are indexed by an image receipt. Run and Build identities live in PostgreSQL, and a stopped Run with a technical failure can still be retried. The archive directory alone cannot prove eligibility.

## Goals / Non-Goals

- Preserve exact bindings for current Triage and Delivery configurations, active Runs, and open PR rework.
- Keep the inspection available with the stand down and expose a preview with byte estimates.
- Preserve PostgreSQL, object storage, archive receipts, configuration, and worker caches.
- Keep automatic startup cleanup confined to disposable caches.

## Decisions

- Use the launcher lifecycle lock and inspect a disposable, network-disabled PostgreSQL copy with the original volume mounted read-only. Derive installed database location and image from the resolved Compose model.
- Classify archive identities from pinned Job templates and signed JobSpecs, Run ownership, current Flow closures, and installed execution contracts. Keep an archive unless every matching execution is terminal, associated with a terminal Factory Run, and outside the protected configurations and Runs.
- Remove only checked regular archive files. Recheck the file and receipt before removal. A second application skips archives already removed.

## Risks / Trade-offs

- The inspection needs space for a disposable database copy in Docker. A failed or unsupported inspection prevents removal.
- Reproducing a terminal Run whose archived image was pruned may require recovering that exact image from another copy.
