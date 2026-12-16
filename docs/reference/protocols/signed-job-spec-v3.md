# Signed JobSpec execution contract v3

Status: strict schema, compatibility negotiation, stable server-side template
derivation/signing, lease-scoped download authorization, Agent-side
protected-input staging, the pre-source/pre-spawn permission gate, and the
qualified containerd and Microsandbox projections are implemented. The shared
protected tool-action gate and redacted lease-bound exchange are implemented,
but the production Agent-local helper/IPC path and exact Codex action adapter
are not release-qualified. Host and unqualified isolation providers remain
ineligible for v3.

Revision 3 adds protected managed execution without changing the bytes or
meaning of revision 1 or 2. The signed envelope, signature verification,
source, Octa, provider-neutral runtime, cache, output, lease binding, and
validity rules remain the existing contracts. The authenticated top-level
`protocol_version` selects the strict decoder only after signature
verification.

## Compatibility and rollout

The server supports execution contracts `1..=4`; [revision 4](signed-job-spec-v4.md)
adds explicit source-free managed Jobs. Released Agents that have not
implemented protected input staging and enforcement continue to advertise
`1..=2`, negotiate v2, and remain eligible for ordinary v1/v2 Jobs. They are
ineligible for v3 Jobs. An Agent must not advertise v3 until it can enforce the
complete semantic vocabulary and protect the managed execution layout.

The Agent also compares every verified payload revision with the revision
selected for its registration. A server cannot bypass negotiation by placing a
validly signed newer payload in an older registration. Such a payload is
rejected before workspace creation, source materialization, secret delivery,
or process spawn.

### Qualified selected-source visibility extension

`factory.source_scope` is optional and omitted for historical Jobs. Its presence
requires `source_visibility_v1` after the unchanged twenty v3 enforcement entries.
Placement must require that semantic capability, not just protocol v3 support;
older strict decoders reject the added field and capability. No released fixture
bytes or unscoped Job meaning change.

The scope contains `resource_digest` (SHA-256 of the canonical frozen
`FactoryTaskSubject` JSON, including candidate identity when selected) and a
strictly ordered, bounded, nonempty `selections` array. Each selection has a
canonical repository-relative `path` and optional inclusive one-based
`lines: { first, last }`. A path exposes that file/subtree; a line view exposes
only the selected lines, with blank preceding lines to preserve original line
numbers and no content after the last selected line. Root, traversal, duplicate,
and malformed range selections are rejected. Line views are read-only. Explicit
writable overlays cannot cover a parent or neighbor outside selected visibility.
The independent `subject_digest` retains Work correlation and confers no code
access.

The Agent prepares a private filtered source view before execution; the complete
exact checkout is retained for trusted reconstruction/capture and is never the
selected guest mount. The view is a distinct canonical sibling under that Job,
not a link or writable scratch/protected-input alias. Copying is bounded by the
signed resources and observes cancellation/deadline. A selected file that cannot
be read safely or a scope unsupported by the selected backend fails before
spawn. Source absence never selects this extension or resolves VCS.

The Microsandbox path/line projection has a real VM qualification covering
unselected path and line canaries, read-only enforcement, retry, cancellation and
cleanup (`selected_source_job_hides_unselected_paths_and_lines_on_microsandbox`).
The portable Agent case additionally verifies that the trusted checkout remains
intact. This is separate from containerd or Windows qualification; capability
advertisement must follow each supported route's evidence.

The selected view preserves empty directories and the owner executable bit of
regular repository files. Files remain private to the Job; special permission
bits and access for other host users are not copied. Unselected directories and
files remain absent. A newly selected writable directory can be initialized
without granting write access to its read-only parent.

Controlled-reader composition transfers the same selected view to the confined
reader; its main harness receives neither that view nor the trusted checkout.
Selected writable directories also pass real Microsandbox retry/cancellation
qualification. Individual writable files pass the same real-VM lifecycle checks
with the [pinned guest file-mount repair](../../../config/runtime/microsandbox-agentd-v1/README.md).
This common runtime repair avoids opening an existing bind target for writing
inside its read-only parent; the parent receives no additional authority.
The Agent advertises selected visibility only for the actual SDK-selected
guest bytes matching the architecture-specific qualified SHA-256, and rechecks
them before selected-source VM creation. Unchanged upstream 0.7.6 and unknown
guest payloads remain ineligible for this extension. Local-stand installation
retains the payload digest and includes it in execution environment identity;
the host runtime version and historical unscoped Jobs are unchanged.

## Strict v3 shape

`JobSpecV3` retains the common Job and toolchain identity fields and uses these
v3-only sections:

- `execution_deadline_unix_ms` is the exclusive absolute execution ceiling in
  Unix milliseconds, independent of the `issued_at` / `expires_at` window used
  to admit the signed specification;
- `execution` selects a protected input containing the server-generated
  Octafile, an ordered non-empty list of exact Octa task names, and at most one
  logical node-scoped credential profile;
- `factory` optionally carries only bounded logical Factory identities,
  immutable configuration version, Flow Run, Workflow Cycle, Node Attempt,
  input and subject digests, optional writable source directory roots, and
  explicit optional ChangeSet instructions;
- `protected_inputs` contains bounded logical Artifact identities, exact sizes,
  lowercase SHA-256 digests, media types, and canonical destinations below
  `/octacity/protected`;
- `permissions` carries the complete deny-by-default Factory Permission Set;
- `required_enforcement` carries the complete ordered semantic enforcement
  vocabulary.

The canonical language-neutral example is
[`shared/protocol-fixtures/job-spec/job-spec-v3.json`](../../../shared/protocol-fixtures/job-spec/job-spec-v3.json).
Equivalent v1 and v2 fixtures freeze the exact bytes emitted for the released
legacy revisions.

All v3 objects reject unknown fields. Canonical collections reject duplicate
or out-of-order entries. Identities, paths, media types, command arguments,
entry counts, and aggregate protected-input bytes are bounded before they can
influence allocation or execution.

The server freezes the Node Attempt deadline in its persisted template. Signing
or replay cannot extend it. An eligible Ready transition in the last fractional
second retains the exact millisecond ceiling; the signature expiry is capped
at the first whole second outside that ceiling. The Agent applies the exact
execution deadline to protected-input staging, source acquisition, ChangeSet
materialization, identity preparation, execution and ChangeSet capture. Started
execution can outlive signature validity, but cannot outlive its execution
ceiling. Deadline cancellation drains trusted preprocessing adapters within the
configured cancellation grace; a late identity lease is explicitly revoked.

Factory admission reserves the sum of the complete DAG's signed artifact and
report byte ceilings against the Node budget, including initially blocked Jobs.
For managed Jobs, deleting an upload does not replenish its execution output
ceiling. Ordinary Build Retry has no Factory claim authority; the configured
Factory RetryNode control admits any new execution through normal fencing and
budget checks.

## Protected inputs and managed Octa execution

The signed manifest contains no object-store URL, authorization header,
credential, lease fence, or transfer bearer. Lease-scoped transfer grants are
separate short-lived transport values. They are minted only after the Lease
commits, never outlive that Lease, and repeat the signed metadata so the Agent
can require an exact match before touching its filesystem. Grant replay never
persists a capability URL in the stable Job template or signed payload.
Transient capability-mint failures keep the committed claim replayable under
the same Lease identity. A permanent manifest, publication, or integrity
failure atomically fences that Lease and records a server-owned
infrastructure failure; it is never returned as a retryable assignment.

The Agent accepts capabilities only from configured HTTPS origins (plus
explicit loopback HTTP for a local stand), disables redirects, bounds each
download, and verifies exact length, digest, and media type. It resolves every
portable destination below the reserved root without following symlinks or
Windows reparse points, publishes only a fully validated temporary file by an
atomic rename, and seals the complete subtree read-only. Immediately before a
runner may receive the root, the Agent walks it again, rejects added or
replaced entries, reopens each file without following the final link, and
revalidates size and digest. Partial state is removed on every failure, and
its stable errors contain no source bytes, capability URLs, credentials, or
host paths.

The managed Octafile is selected by logical protected-input identity. It
cannot be replaced by a workspace-relative repository path. Every named task
must be explicit and unique. Backends expose only the fixed portable roots
`/octacity/protected`, `/workspace/source`, `/workspace/scratch`, and
`/workspace/output`; protected inputs are always read-only, source mode follows
the signed permission set, and the scratch/output roots are distinct writable scopes below one private
Job. v3 rejects direct Host execution.

Optional `factory.source_write_paths` narrows an explicitly granted source
read/write mount to canonical repository-relative directory roots. The list
must be nonempty, sorted, disjoint and bounded; `.` and platform-specific paths
are rejected. Agent prepares missing directories before credential provisioning
and rejects file, symlink or reparse redirects. Backends project the source base
read-only and expose only these directory overlays as writable. Absence preserves
the signed source mount mode and never derives roots from capture filters.

## Factory Permission Set

The permission set contains canonical ordered allowlists and ceilings for:

- exact plugin, executable, and tool identities;
- exact executables with fixed-length argument patterns whose entries are
  either exact values or wildcards carrying an explicit positive UTF-8 byte
  ceiling; the aggregate pattern is bounded independently as well;
- descendant and total process counts;
- non-overlapping portable filesystem roots and mount modes;
- exact DNS names or canonical IP addresses;
- logical secret and workload-identity profiles;
- CPU, memory, writable disk, and elapsed time;
- output kinds and Artifact/report count and byte limits.

Command executables must occur in the executable allowlist. Octa plugin
digests must exactly match the plugin permissions. Permission resource,
network, identity, and output authority must be no broader than the common
signed runtime and output sections. Unrestricted network access is invalid for
v3.

When `execution.credential_profile` is present, it must be the sole logical
secret profile in the signed permission set. When it is absent, the permission
set must grant no secret profile. The Factory Configuration freezes distinct
model, evaluator, source, and delivery profiles. The application resolves a
profile only for its trusted consumer: coding, evaluation, source resolution,
or delivery. Cross-purpose requests are rejected before any credential bytes
are materialized. In particular, a coding stage cannot resolve delivery
identity, and an evaluation stage cannot receive a writable candidate mount.
Credential values remain transient secret-provider output and are excluded
from the JobSpec, persisted templates, logs, traces, and debug formatting.

The baseline v3 contract requires its twenty ordered enforcement capabilities,
including protected-input integrity, read-only publication, workspace
separation, and managed Octa execution. Independently qualified extensions add
their capabilities only when the corresponding signed fields are present.
Unknown capability values are rejected.

## Trusted ChangeSet capture policy

A node with explicit source write authority may carry one signed
`factory.change_set_capture` instruction. The instruction fixes the canonical
author and committer identity, deterministic Unix commit time, optional patch ceiling, and
the complete capture policy. Nodes with read-only source authority reject this
instruction. An Agent without an operator-verified `change_set_capture`
tool rejects it before source materialization.

For either versioned `commit_style`, the Server sets `committed_at` to the
persisted Node Attempt start time in Unix seconds when it prepares the signed
JobSpec. An installed template may omit the time. Signed instructions require
a positive value. The Agent includes the signed attempt ID in the
`Factory-Node-Attempt` trailer.

`conventional_v2` takes a proposed Conventional Commits subject from the
completed Coder report. Its structured output carries `commit_subject`
alongside `result`. Coder returns a string or `null` when there is no proposal.
The provider schema leaves the subject's length and syntax to Git capture, so
an empty, long, or malformed subject string falls back to a generic subject
when the report fits its output limits. Octa limits the final message and the
encoded structured result to 256 KiB each. `result` and `commit_subject` share
those limits, and the complete report counts toward the signed output limits
and the Run's output budget. The Server projects only `result` into the pinned
Flow schema.

The Agent reads the normalized report within the managed Output root, up to
512 KiB or the lower signed output bound. The subject must be a single line of
at most 72 Unicode characters and pass format and secret checks. The Agent
omits proposed text from capture request debug formatting. If it has no usable
subject, it uses `chore(factory): capture candidate changes`. For an unchanged
tree it uses `chore(factory): capture unchanged candidate`. Replaying capture
with the same signed inputs, accepted subject and workspace tree preserves the
Git identity.

`conventional_v1` retains its deterministic first-path subject and count of
other files. It identifies unchanged candidates separately.
Instructions without `commit_style` retain the historical message and time.
Styled captures require the matching `change_set_commit_style_v1` or
`change_set_commit_style_v2` capability on the selected Agent route. The Agent
registers these capabilities after the trusted capture tool is installed and
verified. The v2 capability also requires workspace anchoring and host support
for rooted reads without following links. A signed `conventional_v2` capture
must set `execution.workspace_root` to `/workspace`. The commit-style capability
follows any `source_visibility_v1` requirement in the signed capability list.
Readiness uses the same commit-style requirement as Job placement.
Older Agents can continue running historical captures. New styled Jobs wait for
an Agent that advertises the capability. Deploy the Server that understands the
capability before upgrading Agents that advertise it.

The policy contains canonical repository-relative allowed prefixes and
forbidden control-path prefixes, positive changed-path, per-file, and aggregate
byte ceilings, an explicit empty-change disposition, an explicit binary
disposition, and a canonical non-empty selection from the stable built-in
secret-detector vocabulary. `.` denotes the repository root; absolute,
traversing, empty-segment, platform-specific, control-character, duplicate,
and out-of-order paths are invalid. Arbitrary regular expressions are not part
of the signed protocol because their semantics and resource costs would not be
portable or deterministic.

Allowed capture prefixes filter resulting changes; they may name individual
files or overlap. They do not create directories or writable mounts. Explicit
`factory.source_write_paths` is a separate runtime restriction. Factory Build
admission for a node with a frozen capture directory scope requires every Job
to retain both that exact capture filter and the same signed writable roots.

After a successful runner and before workspace cleanup, the trusted Agent
re-resolves the owned Git root and requires it to be the exact workspace. It
creates a candidate whose sole parent is the checked-out predecessor: the
original exact base for implementation, or the accepted candidate reconstructed
before a rework stage. Its bundle nevertheless contains the complete candidate
lineage needed above the original exact base. Capture parses Git's no-rename raw
diff and permits only deletion, regular-file, executable-file, and symbolic-link
modes. Submodules and other modes fail closed. Every
materialized changed object must retain trusted ownership; symlink targets must
remain lexically inside the repository, and Windows reparse points are
rejected. File sizes and contents are read from the candidate Git objects, not
trusted from mutable harness output. Selected secret detectors apply to the
exact candidate blobs, while binary blobs require an explicit `allow` policy
and remain subject to the same size ceilings.

Each non-deleted path records the raw SHA-256 of its candidate blob, computed
from the bytes already inspected by capture. The manifest separates `changed_paths`
against the direct parent from `cumulative_changes`, an original-base revision and
path index against the immutable bundle prerequisite. Both indices are ordered,
unique and bounded; cumulative observations also obey the signed path-count,
per-file and aggregate-byte ceilings. Inherited unchanged blobs are read only
when their hashes are absent from the current inspection. Required public Work
updates therefore survive rework without forcing unrelated edits; removing or
reverting a previous addition removes it from the cumulative result.

Only after all checks pass may capture create the temporary ref, bundle,
optional patch, and manifest. Policy failures use stable typed diagnostics that
do not echo paths or candidate contents. A rejected capture therefore supplies
no authoritative candidate identity and publishes no accepted ChangeSet;
server-side acceptance and Artifact publication are separate later boundaries.

An optional `observation` on the capture instruction declares a logical Report
`name` and an immutable `schema` with `identity`, `version`, and `sha256`. Its
name cannot replace capture products or the selected adapter's model records;
it never selects a filesystem path. The Agent derives the closed
`candidate_revision`, `candidate_digest`, `input_digest`, and `fresh_until`
record after the actual commit and manifest exist. The input digest and expiry
come from signed Factory causality and the original execution deadline, rather
than model output or renewable Lease expiry. These invocation facts remain
outside the installed capture policy to avoid a circular input identity.

The Report consumes its own signed count and byte allowance. Its immutable
schema and trusted producer must match declared evidence. Server acceptance
independently compares all four fields with the verified retained candidate and
input, and rejects expiry beyond actual retention. Candidate contents and path
inventory stay in opaque Artifacts; the Report exposes neither. Without the
optional descriptor, the existing capture wire representation is unchanged.

The trusted lifecycle publishes the exact regular files through the generic
bounded output protocol using the reserved names `change-set.bundle`,
`change-set-manifest.json`, and, when enabled, `change-set.patch`. They consume
the signed Artifact count and byte limits. Runner declarations cannot replace
one of these names. The coordinator independently verifies and publishes the
bytes before terminal completion, while Factory coordination accepts a
candidate only from the current successful linked Build when its published
Artifact identities, canonical manifest, component digests, exact base, Node
Attempt, and current Factory/outbox fences all agree. Exact lost-response replay
returns the same candidate; stale or mismatched evidence cannot append one.

Every validation, evaluation, and rework Job carries one strict
`factory.change_set_materialization` instruction plus exactly identified bundle
and manifest protected inputs. The source plugin still materializes the
original exact base. Before runner start, the Agent verifies canonical manifest
bytes, component sizes and digests, capture-tool identity and bundle prerequisites.
It imports only the bundle's reserved capture ref with ambient Git configuration
and hooks disabled, verifies the candidate's direct parent and ancestry back to
the original base, and checks both path indices against Git. A different cumulative
base or candidate content hash is rejected. Public-deliverable qualification requires
the cumulative index; its presence grants no writable scope or Artifact access.
The Agent checks out the exact candidate, removes the temporary ref,
and requires a clean worktree. No external branch or remote ref is consulted as
candidate authority. Evaluation receives this reconstructed source through a
read-only backend mount; validation and bounded rework receive only the mount
authority declared by their signed permission set.

A recapture may set `factory.change_set_materialization.keep_base_head` on a Job
that also carries a signed capture instruction. After the same bundle and tree
verification, the Agent keeps the verified candidate files and returns Git HEAD
to the exact Work base. The resulting capture is one commit on that base.
This mode requires the Agent capability `change_set_capture_on_work_base`.
An omitted flag preserves the candidate checkout and its commit as HEAD.

A PR correction can additionally specify `factory.change_set_capture.retained_paths`.
The Server derives these ordered paths from the original publication's immutable
capture proof frozen into the admitted rework input. A Flow selecting a
retained capture must select that exact artifact reference. The Agent reports
a SHA-256 for each path that still names a
regular file in the exact new candidate tree, or `null` otherwise. It reuses
the verified mode, size and digest for paths already present in the cumulative
index and reads only the remaining paths from the Git tree. The
`retained_files` map records those observations separately from the changed-path
and cumulative indices. The Server checks that the keys match the frozen
selection before counting a file as a required deliverable. This requires
`change_set_retained_deliverables` and leaves the bundle prerequisite unchanged.
The Agent applies the existing aggregate canonical manifest byte limit to the
serialized document, including all three indices and its final newline,
before writing it. Readers enforce the same limit before decoding. The
canonical bytes of existing manifests remain valid.

The bundle and capture manifest remain host-only reconstruction inputs. Their
identities and digests stay in the signed protected-input manifest, but the Agent
seals a separate runner subtree excluding those two exact logical identities.
It revalidates both trees before spawn and removes both during Job cleanup.
The backend mounts only the runner subtree at `/octacity/protected`; no model
receives the original bundle or manifest through that mount.

## Placement and capacity diagnostics

Registration inventory exposes `factory_executions` separately from ordinary
`executions`. Each entry binds one validated execution route to its canonical,
ordered semantic enforcement ceiling. The nested provider identity is
diagnostic evidence only: placement matches the provider-neutral mode,
platforms, execution guarantees, and every capability in the signed
`required_enforcement` list. An Agent may advertise these entries only while
also advertising execution-contract v3, and only for a non-Host route already
present in its ordinary execution inventory.

A managed intent with `execution.workspace_root: "/workspace"` also requires
`workspace_anchor: true` on that same Factory route. Omitted inventory means
false; an unrelated qualified route cannot lend this capability. The Agent
advertises it from the exact backend's mount contract, and unqualified backends
refuse the projection. An empty read-only anchor exposes only separately
admitted child mounts, never the host Job directory. Ordinary Jobs and managed
intents without this field retain their existing placement eligibility.

The management Agent projection exposes the negotiated execution-contract
range, ordinary routes, and Factory-qualified route ceilings. Operators can
therefore diagnose a missing semantic control without teaching Factory policy
about containerd, Microsandbox, or another provider name. A route missing even
one required control is ineligible for that Job. Candidate selection continues
past incompatible ready Jobs, so unavailable Factory capacity does not block
unrelated compatible CI/CD work.

## Agent admission boundary

Immediately before source checkout, the Agent intersects the already verified
signed permission set with an independent operator-owned local grant ceiling.
It rejects any widening of plugin, executable, tool, command/argument,
descendant, mount, network, secret-profile, workload-identity, resource, or
output authority. Portable path containment is segment-aware; a lexical prefix
such as `/workspace-escape` is never a child of `/workspace`.

The Agent also requires the single selected execution credential profile to
equal the single signed secret-profile permission before source checkout or
spawn. Missing, additional, or substituted profiles fail closed.

The Agent also requires the lease transfer metadata to exactly repeat the
signed protected-input manifest, requires the protected root to be read-only,
and matches runtime, identity, resource, and output projections against the
same permission set. The selected route must advertise every signed semantic
enforcement capability. Routes advertise none by default and can opt in only
after backend conformance is proven.

Runner, Octa plugin, source plugin, and explicitly selected external executable
files are reopened and rehashed against their verified inventory immediately
before use. Drift, missing local grants, capability gaps, and
repository-requested widening are secret-safe preflight failures: they create
no workspace, perform no source checkout, spawn no process, and never fall back
to Host execution.

After admission, the Agent passes a provider-neutral Factory layout to the
selected backend. Containerd binds scratch/output writable and source according
to its signed mode or explicit directory overlays, binds the protected root
read-only/no-exec, and applies the effective process count to the OCI cgroup.
Microsandbox seals the `/workspace` parent, projects the same source authority
and writable roots separately, partitions their growth quotas so their sum cannot
exceed the Job disk ceiling, binds protected inputs read-only/no-exec, applies
`RLIMIT_NPROC`, and translates the exact restricted-host policy into its
default-deny network policy. Literal IPv4 and IPv6 selections become exact
single-address rules (`/32` and `/128`); DNS selections remain exact domain
rules. The SDK's reserved `host.microsandbox.internal` alias maps to its
per-sandbox host destination only when explicitly granted. This translation
belongs to the Microsandbox adapter and does not grant a private network or
match lookalike DNS suffixes. Both retain the existing CPU, memory, elapsed-time,
identity, immutable image, read-only release/tool, and output supervision
boundaries. Concrete provider names are used only for diagnostics and
composition; signed policy and admission use semantic capabilities.

Apple VF is not Factory-qualified and does not receive v3 Jobs because its
current adapter cannot enforce an exact restricted-host allowlist. Host and
legacy Native routes likewise never advertise the v3 enforcement vocabulary.

## Protected tool-action decisions

The ordinary Unix Agent can install the pinned protected reader and its
provider-local bridge through explicit operator configuration. It binds each
controlled Job to the current lease and coordinator authorizer before protected
input, Source or credential I/O. A missing qualified installation still rejects
signed `tool_control` with `ToolAuthorizationUnavailable` at preflight; a plugin
capability declaration alone cannot qualify an authorizer. The packaged pilot
qualifies the finite structured reader with JEV in shadow mode. Provider
calibration and promotion to bounded control remain separate requirements.

A coding harness proposal is untrusted input. Before any optional model-backed
assessment, the trusted Agent-side adapter must normalize it into one bounded canonical action covering
the exact tool and executable identities, concrete arguments, portable paths
and access modes, network destinations, logical secret and workload-identity
profiles, descendants, resources, and output authority. The action must fit
both the signed Factory Permission Set and the independent local/backend
ceiling. An out-of-envelope or malformed action is denied without invoking a
Decision Signal provider.

Deterministic policy then hard-allows, hard-denies, or marks an in-envelope
action for bounded `tool_risk` assessment. The provider receives only a
domain-separated proposal digest and bounded counts; it never receives raw
commands, paths, profile names, credentials, or secret material. Consuming code
can preserve allow for that same digest or narrow it to deny/escalate. Missing,
invalid, mismatched, or unavailable assessment applies the configured
deny/escalate fallback and cannot increase authority. Durable decisions contain
only the proposal digest, disposition, decision source, and optional immutable
receipt digest.

Immediately before backend use, the Agent canonicalizes the proposed action
again, compares its domain-separated digest with the decision, requires an
`allow` disposition, and reapplies both signed and local/backend permission
ceilings. Only the exact canonical value returned by this final gate may be
executed; a separately retained or modified proposal is not an executable
authorization. Stable errors and `Debug` output redact raw action material.
Cancellation is checked again after the coordinator exchange: an allow response
cannot release the action if that same exchange cancelled the leased execution.
Codex hook formatting also omits provider-controlled tool names and call IDs.
The private broker channel accepts one length-prefixed neutral v3 proposal,
bounded before allocation to 4 MiB. Reading and fenced authorization share the
same cancellation and timeout scope. The resulting authorized value is for the
trusted protected dispatcher, not evidence that an untrusted harness enforced
the disposition.

The signed managed execution declares `tool_control` whenever its permission
set contains protected tools. The declaration names the exact signed plugin,
the mode (`deterministic` or `tool_risk`), and an exact canonical plugin capability
selector. The shared v3 proposal and coordinator protocol define the neutral
action shape; the mode selects the decision mechanism, not hook semantics.
Intrinsic validation checks selector syntax and signed plugin membership without
choosing a harness vendor. Agents missing the exact verified, semantically
qualified plugin capability are rejected at placement and again at preflight.
The Codex adapter separately pins `codex.blocking-pre-tool-authorization.v1`;
declaring that selector alone never qualifies its enforcement. Managed
execution without protected tools omits `tool_control`, so ordinary CI/CD and
Factory tasks without per-action control retain their existing behavior.

Every present `execution.tool_control` also requires explicit
`response_limits: { per_call_bytes, total_bytes }`. `per_call_bytes` is positive
and at most 4 MiB; `total_bytes` is at least `per_call_bytes`. These signed
physical tool-response limits are separate from Artifact/report publication
limits and are never inferred from them. The installed task policy selects the
allocation and its frozen identity includes it. Tool-free tasks omit control
and retain their previous payloads.

The controlled reader must reserve bytes atomically from one shared Job quota
before each physical read. It passes at most the smaller of the signed
per-call allowance, local ceiling, and remaining aggregate quota to its backend.
Every produced backend response consumes the aggregate even when cancelled or
withheld; repeated action digests grant no free output. A known completed
response refunds only unused reservation bytes. Failed or dropped reads retain
their reservation when their produced byte count is unknown. Exhaustion
prevents another physical read. This allocation does not establish physical
helper CPU/memory/teardown enforcement.

The private protected-reader channel uses a length-prefixed JSON request with
`schema_version: 1`, `operation: authorize | read`, and the complete neutral v3
`proposal`. An `authorize` request waits for the fenced broker disposition but
does not execute a helper, reserve response bytes, or return file contents. A
`read` request obtains current authority again before its physical operation;
successful preflight is never a reusable grant. Both use the same canonical
proposal identity, so server-side Decision Signal deduplication still applies.
Unsupported versions, operations and unknown fields are rejected. The existing
status-byte/length response returns an empty body for authorization success.

Octa 0.6.0 supplies the pinned synchronous Codex `PreToolUse` integration and
requires a protected native helper. OctaCity composes the bounded parser,
deny/allow output encoder, redacted broker request, local permission checks,
fenced request/receipt response binding, and final unchanged-action gate with a
separately confined reader. It does not manufacture exact path, host, secret,
descendant, resource, or output requests by copying the complete Job ceiling:
the generic Codex hook document does not prove those effects. Only the exact
installed structured reader is qualified by this path; arbitrary shell or edit
hooks gain no authority. Ordinary CI/CD retains its existing behavior.

The pinned [Codex 0.161.0 unified-exec adapter](https://github.com/openai/codex/blob/rust-v0.161.0/codex-rs/core/src/tools/handlers/unified_exec/exec_command.rs)
reports `Bash` with only `tool_input.command`; it omits the effective execution
directory and other execution parameters. The [pinned hook serializer](https://github.com/openai/codex/blob/rust-v0.161.0/codex-rs/hooks/src/events/pre_tool_use.rs)
preserves resolved JSON arguments for MCP tools. Therefore a finite structured
MCP operation can supply exact action inputs; arbitrary shell text cannot prove
its filesystem or process effects. Native `Read` is not an assumed hook name,
and `apply_patch` must not be treated as an authorization-grade `Write` record.
The [official hook coverage contract](https://developers.openai.com/codex/hooks/)
also permits specialized paths to bypass hooks. Qualification consequently
requires an outside-harness protected dispatcher and independent backend
enforcement, with narrower harness mounts; hook `allow` alone is insufficient.

The adapter component supports an operator-installed structured MCP reader
with exactly one `path` argument. Its recipe pins the canonical MCP tool name,
tool and reader executable identities, and resource/output bounds. It produces
one portable read path and no network, credential or workload-identity request;
extra input fields and native shell/edit hooks are refused. The normal Agent
composition installs the verified MCP bridge and lease-bound dispatcher for this
recipe. The adapter's parser alone still cannot execute an operation or
establish backend enforcement.

The Agent's protected-read dispatcher composes the lease-bound broker with an
installed reader outside the harness. Only the consumed, non-cloneable action
proof reaches that reader; it must check its exact tool, executable, arguments
and read effects before I/O. Authorization and reading share one deadline and
cancellation scope. The dispatcher withholds cancelled or oversized responses;
the backend owns confinement, bounded allocation and physical cleanup. Public
temporary-file tests cover dispatcher composition and rejected-action isolation.
The packaged PostgreSQL-backed controlled-tool pilot additionally covers the
ordinary Agent installation, released bridge, actual confined read, Server
receipt and restart durability; see
[backend contracts](../../testing/backend-contracts.md#packaged-controlled-tool-risk-execution).

The Unix rooted-read component retains an opened source-directory handle and
opens every relative directory and final file with `O_NOFOLLOW`. Absolute paths,
parent traversal, symlink ancestors and non-regular final files are refused;
renaming or replacing the root path does not redirect its retained authority.
The root itself must come from the trusted Job source namespace. This component
does not establish mount isolation or immutability, and Windows explicitly
refuses it until an equivalent handle-based implementation is qualified.

The rooted backend obtains its provider-neutral `ProtectedReadRecipe` from the
trusted `installed_rooted_reader` inventory port. It compares the complete
consumed action against that recipe before reading; an otherwise authorized
different executable or command cannot select the built-in reader. Portable
source paths map only below its retained physical root. The operator-installed
inventory pins the reader and bridge binaries and entrypoints; normal Agent
composition verifies them before advertising controlled tools. Physical
filesystem calls run in the separately supervised helper, whose backend must
enforce teardown; an async response timeout alone cannot terminate a blocking
kernel operation.

The Unix private-reader component accepts the same bounded neutral proposal
frame through an owner-only socket. `ProtectedReadDispatcher::read_channel`
authorizes exactly once and consumes the resulting proof in the installed
backend. Responses carry a status byte (0 success, 1 refusal), a big-endian u32
byte count, and at most the dispatcher response bound. An empty successful read
remains distinct from refusal. Each connection serves one request and stays
open until the peer closes it, cancellation occurs, or its operation deadline
expires; the pinned vsock transport can lose queued bytes on immediate host
closure.

`ProtectedReadChannel::attach` couples listener ownership to the existing
`RunningExecution`. Main completion, kill, and destruction cancel pending
reader exchanges and remove only the owned socket identity. The confined
composition separately accounts for helper CPU, I/O and elapsed consumption,
combines main/helper resource peaks conservatively, and seals helper activity
before terminal accounting. The signed shared response quota remains a separate
byte limit. Socket lifetime tests alone do not qualify these physical bounds;
they are covered by the confined reader and packaged backend contracts.

## Stable template derivation

The server persists a stable unsigned template before a Job becomes ready.
For Factory-owned Jobs the application repeats the four-way intersection of
Project, Factory Configuration, task, and local permission ceilings at this
boundary, converts only the narrowed result to the shared v3 representation,
and binds it to the exact source revision, Factory causality, protected-input
metadata, generated Octafile/task identities, and required enforcement
capabilities.

Attempt identity, Job identity, issue and expiry times are added only when the
ordinary Job state machine moves the Job to `Ready`. Signing validates the
complete resulting `JobSpecV3` first. A retry therefore derives the same
stable intent with fresh bounded lease-time identity, while Factory input can
never expand Project authority.

Stable template types cannot represent object-store URLs, bearer tokens,
credentials, lease identities, or fences. Those short-lived transfer values
remain outside both the persisted template and signed payload.

## Validation order

Consumers perform these steps in order:

1. bound and decode the envelope;
2. verify the Ed25519 signature over the exact payload bytes;
3. select the decoder from authenticated `protocol_version`;
4. enforce strict JSON decoding and all v3 semantic invariants;
5. compare the payload revision with the negotiated registration revision;
6. revalidate local grants, resolved paths, executable identities, profiles,
   and backend capabilities immediately before protected activity.

Steps 5 and 6 can only reject or narrow signed authority. No provider name,
repository file, model output, transfer grant, or local fallback can widen the
signed v3 intent.

## Qualification and ordinary compatibility

Retain the actual signed target and non-Host backend identity in real-backend
completion evidence; successful fixture dispatch alone cannot qualify v3.
Exercise both permitted behavior and refusal of missing or widened permissions
on the selected backend. A preview, skipped runner or ordinary v2 pass is not
a substitute. The v1/v2 canonical fixtures and ordinary Agent/Build contracts
remain separate required gates under Factory-disabled configuration.

The [Factory operations guide](../../operations/factory.md) distinguishes those
mode and qualification boundaries, provider rollout, recovery and exact retained
evidence. Changing a provider/model recommendation never changes this signed
execution authority.
