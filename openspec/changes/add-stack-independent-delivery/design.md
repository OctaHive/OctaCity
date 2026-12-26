## Context

Factory admission already resolves compatible execution contracts into an immutable Run snapshot. Ordinary Builds materialize from that snapshot as their inputs become known. Delivery also has a repository check plan and trusted verifier that records outcomes for the exact candidate. The local installer currently enriches its verification guest with OctaCity-specific dependencies and restores every available historical Delivery image in each Agent home.

## Goals / Non-Goals

**Goals**

- Reuse Project configuration, Build preparation and verified results as the ownership boundaries for environment selection and evidence.
- Keep role invocations and verification isolated while reusing immutable content.
- Qualify the same Delivery graph on OctaCity and a second stack in disposable environments.

**Non-Goals**

- Changing the existing Delivery stages, evidence gates or PR authorization model.
- Creating a universal package manager or guessing a project's required tests from its files.
- Migrating old archives to a new format or performing automatic deletion of retained Run inputs.

## Decisions

### Select execution inputs through reviewed Project configuration

Extend the existing Project-scoped check and execution bindings with a versioned preparation contract. It selects a qualified execution platform, immutable image reference, trusted preparation command or adapter, permitted input paths and sources, and the invocation's limits. Reuse an existing Build Configuration wherever it already captures the required setting. A prebuilt image with an explicitly empty dependency set supports simple projects. Projects with separate build and browser requirements can select separate environments for their checks.

Project policy versions hold Project-local named `environment_bindings`. A Build
Configuration selects names from one exact policy version by Pipeline node ID.
Publication compares the full Job execution template and the Build runtime's
image, target platform and resource ceilings. The binding is optional and its
absence retains the prior serialized definition. Execution of a new selection
requires prepared inputs before Job dispatch.

Keep the compatibility major and the approved environment bindings in the existing Run snapshot. Each execution slot records the exact Build Configuration, the Project policy version and a digest over the selected Pipeline node names and reviewed contracts. The immutable publications supply the contract body. Admission records these choices without reading dependency files or contacting registries. A Build retains its source revision and concrete prepared input identity as materialization occurs. A candidate that changes an allowed lockfile uses a distinct dependency set under the original toolchain and permissions. Post-review checks and PR rework use the same path. A change to the preparation contract itself follows reviewed adoption instead of taking effect from candidate source.

Admission reads the environment selection of each exact Build Configuration and validates each selected Project policy version once. Each Build still pins its own selected contracts. Preparation checks the selected policy and Pipeline together and recomputes the original digest from that qualified selection. Replay reads the recorded Run snapshot.

Repository-name heuristics and a single image containing every supported stack were considered. Explicit bindings allow the operator to qualify a custom toolchain and bound its authority before admission. The OctaCity-specific UI environment becomes a Project selection. Its locked Rust, Octa, Node.js and browser prerequisites continue through that selection.

### Prepare and cache immutable content before running project commands

Use the existing preparation and storage owners for a bounded fetch phase. Resolve the declared dependencies from the exact selected revision after the source becomes available. Verify the base image by digest and validate dependency artifacts using the approved contract and its integrity metadata. Network access for preparation is limited to the configured sources. Separate preparation grants from the permissions of Coder and verification. Mount immutable inputs read-only and keep temporary outputs scoped to the invocation.

Factory materializes dependency files under the existing fenced private input publication for the selected Build operation. Published Git sources use the frozen revision. For an unpublished candidate, the VCS host stages the exact retained bundle privately. The Git adapter imports it into a disposable bare repository, checks the candidate commit and its recorded ancestry, then reads the selected regular files. The private document binds their contents and digests to the admitted environment and exact source. A retry of the same published operation restores that document before doing further Git reads.

The VCS host uses one deadline for scratch preparation, staging and adapter execution. It transfers bundle bytes only to a running worker and cancels queued staging when the operation stops. The adapter decides whether it needs scratch, so provider-specific reference syntax stays in the adapter. The host requires scratch for staged inputs and retains ownership through cleanup. A started adapter receives cancellation while the host awaits its first response, including after stdout closes. After receiving a frame, the host cancels the process group directly. The host waits for workspace cleanup only within the configured grace period and the operation deadline plus grace. The worker keeps ownership if removal must continue in the background.

On Unix, hosted Git stays in the host-owned adapter group. Standalone Git and Windows Git use a private process group. Both output streams share one drain budget after exit. The adapter enforces the diagnostic limit while reading stderr and drains excess bytes independently of the stdout limit. It validates captured file sizes against the tree before returning the bytes. An advertised object of a type other than commit, explicit bundle or pack corruption, and ancestry mismatches reject the candidate permanently. An unresolved thin-pack delta rejects a candidate with a complete Git object store. With a promisor remote the same failure stays retryable. Temporary failures reading the staged bundle or accessing local Git storage during clone, import or validation remain retryable.

Check retained bundle size before reading it and pass the remaining lockfile byte allowance into the VCS request. The operator owns the Git process and scratch storage limits. The Project budget governs dependency bytes and the elapsed preparation window. For new publications, charge the full encoded receipt and package payloads to the storage allowance. A prebuilt environment still charges its receipt to the storage allowance and shares the preparation deadline. Validate destination collisions using the same rules as the signed input manifest before any package fetch. Reserve the complete manifest once and authorize each object write against that reservation. A timeout while acknowledging the final metadata commit leaves the same Build operation retryable. Classify missing, expired and corrupt storage and object-write timeouts separately from service outages. This includes candidate publication metadata recovered through the existing execution claim and Project ownership gates.

Readiness reports at most one environment observation per Flow step, independently of Agent capacity. It reads each exact Build Configuration and selected Project policy version once per request. It checks Build Configuration and Pipeline visibility before evaluating the facts and before returning them. Candidate failures or revoked access leave a partial step observation unknown unless a visible candidate establishes a blocked result.

The built-in HTTPS SHA-256 adapter interprets reviewed versioned manifests of immutable files. Each input names its exact source, which must also be enabled in the server operator allowlist. The server validates the complete download plan before network access and streams each file within the remaining time and size bounds. Only complete size- and digest-verified bytes enter the existing execution publication. The signed Job receives its Pipeline node's files in the read-only protected input root. The preparation transport holds no Job credentials and adds no Job network grants. Qualify managed task identity before repository I/O, reserve capacity for the completed protected Job manifest, and keep enough lease time to persist preparation failures. After a successful publication, restore packages for the same operation by exact artifact identity and recheck the currently authorized sources. The Build receipt also supplies the package identities used to reconstruct compiler inputs during observation.

Key reuse by the authorized scope, environment and platform identity, preparation contract version and canonical digests of the declared dependency inputs. Save the exact source revision separately in each Build's provenance so equivalent dependency sets can be reused across commits. Coordinate identical misses and publish a complete immutable entry atomically. Use current authorization on cache hits, and retain sufficient provenance and recovery inputs for older Runs. The Octa action cache keeps its existing authority and semantics.

Command and Codex share a bounded cache of verified package bytes within one Server process. Its key combines the owning Project, reviewed environment pin, and ordered lockfile digests. Each Build qualifies the contract, reads its own exact lockfiles and checks input budgets before looking for a hit. It checks allowed origins again before mounting the result. The ordinary fenced Build publication still owns its protected inputs, including on a cache hit. Discarding an in-memory set or restarting the Server leaves saved Build inputs available through their existing recovery path.

Record the private cache key and revision in the same transaction that publishes
the complete Build input manifest. Allocate the revision under a lock for the
cache scope so readers see revisions in commit order. On a memory miss, page
through visible publications in the same Project. Use the latest observed
revision to seek while waiting for a peer and after acquiring the lease. Verify
each package against the new Build's exact plan. Queue invalid keys for removal
and remember the latest revision so a blocked invalidation cannot delay the
next copy. Keep hints on temporary read failures.

Replicas acquire a PostgreSQL lease before downloading. The transaction start
time and remaining local budget fix its cutoff before lock waits. A conservative
local cutoff bounds registry I/O. Acquisition, release, invalidation, write
authorization and publication use cancellation-safe checkouts. Transactions
that lock the Run, release a lease or invalidate a hint enable local PostgreSQL
disconnect polling and cap lock waits on builds without polling. Both paths
preserve stricter session settings. Successful input publication releases its
owner's lease in the same transaction. Releases after failure use bounded
background maintenance and have the lease deadline as a fallback. The per-Server
maintenance queue has its own capacity independent of artifact pagination.
The cache maintenance task expires leases independently of Compiler readiness.
It scans one index page per tick with a fixed PostgreSQL cutoff during a sweep
and locks only those keys. It batches the locked tuple identities in one
statement in the same transaction. Point lookups run in PostgreSQL and avoid a
database round trip per lease. The cursor retains native PostgreSQL timestamps and their full
microsecond precision across database sessions. Renewed or busy leases remain
for later passes.
Existing lookup hints retain their order during migration. Build input
identities and Run snapshots remain compatible.

Hiding a Run removes its keys. The indexed compiler queue tracks the next
eligible input for each manifest. Visible Runs retain published inputs, including
earlier environment receipts without a cache key. The worker claims a manifest
under the Run lock before deleting bytes. Compiler inputs, Project text and
abandoned skill imports each have an independent retention budget. On failure
the worker defers that object and continues with the remaining batch. Select a
bounded Compiler, Project text or Project Skill index page before taking locks.
Keep each queue's last visited key and the original due-time cutoff for the current
sweep. This moves past a busy head and revisits it even as new work becomes
due. Index Build origins by Run for Project text cleanup, preserving both links
already journaled and Builds accepted before their execution receipt. Recheck
current holds after acquiring the linked Build locks. Skip contended Run and
Build and import rows during selection and use nonwaiting locks for retirement updates.
The selected queue owns authorization, acknowledgement and retry. Before giving
permission to delete Project bytes, check the exact file identity, existing
publication fence and current retry timestamp under nonwaiting locks, including
candidates from earlier pages.
A lock conflict leaves the exact input due without changing worker health. A
late acknowledgement after metadata retention also succeeds without recording
another deletion. Index the next due time of abandoned skill objects and
preserve their previous recheck time on upgrade. Within an indexed page, lock
each selected skill import once and retain its durable publication fence. Keep
the exact immutable upload ID, size and digest on each skill queue row for
selection, acknowledgement and published file transfer. Keep the Job and
publication checks for downloads and apply the staging deadline to pending
imports. Backfill the per-file identity from retained import documents without
changing them. Resolve the selected files in their original page order.

Compiler publication and retirement require storage to enforce retirement at
write time. At a probe key in the published object prefix S3 qualifies
conditional creation, unconditional replacement with a retirement marker and
rejection of a new conditional publication. It verifies that the marker is
unchanged and checks deletion at the matching probe key under the legacy
staging prefix. Native Factory readiness checks these capabilities independently
of ordinary artifact health. Failures invalidate their own
qualification without extending the deadline. Immutable S3 operations include
the response body and any verification readback in the same timeout.

Compiler cleanup replaces a payload with an empty S3 retirement marker at its
final address. A conditional PUT at that address cannot restore the retired
payload, even if the request outlives its caller. Ordinary deletion requires a
recorded Project claim so a stale compiler candidate leaves the marker in place
after Run metadata is purged. Job capability expiry remains independent of
physical retention.

A package download in each test command would repeat work and tie a protected verification result to mutable registry state. A dedicated preparation phase also lets the existing Run details distinguish a denied source, unavailable image, integrity failure or preparation timeout from an actual test failure.

### Recover runtime images where execution needs them

Ordinary stand startup validates the local installation and registers the Agents. Imports for images required by an actual operation use the preparation or placement path for that operation, including legacy Builds pinned to archived images. Use available verified local layers first and restore the exact missing image from its retained archive or approved immutable source. Keep per-Agent mutable state separate. Share immutable content only where the runtime supports sharing with the same integrity and authority guarantees. Record bounded preparation and import activity using the existing diagnostic path.

The former eager import made a cold recovery independent of future registry access but filled both homes before any image was needed. Original archives preserve that offline recovery property for each exact image on demand. A missing historical archive blocks only the operation that needs it when no
complete local cache entry matches the exact digest and platform. Check cached
defaults and layer order against the verified OCI documents. The installer and
Agent both count reserves on the destination volume before a cold import.
Apply the Job deadline through lookup, extraction and publication, and preserve
the complete Job reference, including any tag paired with its digest. Check
cache aliases until verified layers are found. If an alias read fails, still
try the exact retained archive. Continue to the next matching copy when the
archive cannot be read, imported or verified, within the same Job deadline.
Apply the same reserve to every copy. If no copy can be used, preserve any
space error from admission or extraction ahead of other copy rejections.
Check the VMDK's backing paths, ranges and SDK quoting for `createType` and
geometry without writing to the cache, then use the SDK for repairs.
The existing managed Job supplies the image identity shown in authorized Run
diagnostics, including preparation timeouts.

## Risks / Trade-offs

- Cold execution can wait for image or dependency preparation. Use bounded preparation, observable progress and cache reuse across equivalent requests.
- A dependency change can require network access during preparation. Apply the retained source policy and verify the resulting snapshot before the Build executes. Preserve the existing mandatory verification gate when preparation fails.
- Eviction can reduce storage while exposing missing recovery content later. Preserve in-use inputs and the sole recoverable copy for a retained execution. Expose the exact missing identity when recovery fails.

## Migration Plan

Add Project-managed bindings as an opt-in contract using the ordinary versioned publication path. Keep published Flow and Configuration bytes, user limits and Run snapshots under their present contracts. The on-demand image path handles these legacy contracts through their recorded immutable references. A new publication can opt into Project-selected preparation after its environments qualify. Roll back future selection by using the earlier published configuration. Runs admitted against the new contract still require a runtime that supports it and retain their original environment and dependency identities.
