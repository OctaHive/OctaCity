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

Keep the compatibility major and the approved environment bindings in the existing Run snapshot. A Build retains its source revision and concrete prepared input identity as materialization occurs. A candidate that changes an allowed lockfile uses a distinct dependency set under the original toolchain and permissions. Post-review checks and PR rework use the same path. A change to the preparation contract itself follows reviewed adoption instead of taking effect from candidate source.

Repository-name heuristics and a single image containing every supported stack were considered. Explicit bindings allow the operator to qualify a custom toolchain and bound its authority before admission. The OctaCity-specific UI environment becomes a Project selection. Its locked Rust, Octa, Node.js and browser prerequisites continue through that selection.

### Prepare and cache immutable content before running project commands

Use the existing preparation and storage owners for a bounded fetch phase. Resolve the declared dependencies from the exact selected revision after the source becomes available. Verify the base image by digest and validate dependency artifacts using the approved contract and its integrity metadata. Network access for preparation is limited to the configured sources. Separate preparation grants from the permissions of Coder and verification. Mount immutable inputs read-only and keep temporary outputs scoped to the invocation.

Key reuse by the authorized scope, environment and platform identity, preparation contract version and canonical digests of the declared dependency inputs. Save the exact source revision separately in each Build's provenance so equivalent dependency sets can be reused across commits. Coordinate identical misses and publish a complete immutable entry atomically. Use current authorization on cache hits, and retain sufficient provenance and recovery inputs for older Runs. The Octa action cache keeps its existing authority and semantics.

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
