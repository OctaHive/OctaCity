# Management REST v1: section-4 workflow

This workflow exercises the complete static-Agent slice: Project, Pipeline,
Repository, Build Configuration and Pool publication; enrollment; manual
Trigger acceptance; Agent execution; and Build diagnostics.

The management API contract is unauthenticated in this release and must only
be exposed on a trusted network. The production `octacity-server` composes
these routes with PostgreSQL-backed application handlers. Its separately bound
Agent listener requires enrollment or current-registration credentials. The
examples use `octacity.example.test:8080` for management and
`octacity.example.test:8081` for Agent traffic.

The optional operator console is not an authentication layer. It is a static
REST client served by the documented same-origin reverse proxy and sends
management requests with browser credentials omitted. There is no login,
session, operator identity, logout, RBAC, ABAC, or supported cross-origin
browser deployment in v1. Any browser or headless client that can reach the
TCP management listener receives the canonical anonymous trusted-network context,
so network admission to that origin is equivalent to management access. An optional
authenticated local proxy transport retains its configured verified principal and
security scope on ordinary management operations as well as integration routes.
The runtime authorizes that configured principal through the existing local policy;
browser headers cannot establish this identity. Keeping one scope lets an explicit
Issue transition retain its original managed native link and reviewed push mapping.

## Prerequisites

The current boundary assumes these server-owned resources already exist:

- VCS integration `55555555-5555-4555-8555-555555555555`;
- enabled manual Trigger `77777777-7777-4777-8777-777777777777`, version 1.

The Pool is created through the endpoint documented below. VCS-integration
management arrives with a later task. Manual, scheduled, and
external webhook Trigger definitions are created through management REST. In the
requests below, replace each illustrative resource identity with the
`resource.id` returned by the preceding create response:

| Resource | Illustrative identity |
| --- | --- |
| Project | `11111111-1111-4111-8111-111111111111` |
| Pipeline | `22222222-2222-4222-8222-222222222222` |
| Repository | `33333333-3333-4333-8333-333333333333` |
| Build Configuration | `44444444-4444-4444-8444-444444444444` |

Every mutation has a stable `Idempotency-Key`. Repeating an identical request
with the same key returns its original logical result; never reuse a key for
different content.

## Static Agent Pool management

Agent reads (`GET /api/v1/agents` and `GET /api/v1/agents/{agent_id}`)
separate process `status` from the operator's `enabled` permission for new Jobs.
`POST /api/v1/agents/{agent_id}/availability` accepts only `{"enabled": boolean}`
with `Idempotency-Key` and Agent-version `If-Match`, under the Agent administer
grant. It preserves enrollment, registration credentials and current work;
enabling cannot undo a committed process-drain command. Existing `/drain` and
`/pool` commands retain their separate semantics.

Agent pages add `active_count` and `total_count` over all visible matching
members before cursor/limit. Active means online, enabled, currently registered
and permitted by the current Pool policy; a busy Agent can still be active.
Detail reads add optional `resources`, with a server observation time and
available CPU/memory/work-disk/state-disk values. Missing observations are not
zero or total capacity. Idle polls and fenced Lease renewals retain only the
latest bounded resource view; older or fenced samples cannot overwrite it.
Optional `inventory.host_details` carries reported hostname, FQDN, OS version
and at most sixteen IP addresses. These diagnostics grant no execution authority.

Task 5.1 adds the following OpenAPI-verified operations:

| Method and path | Purpose |
| --- | --- |
| `POST /api/v1/agent-pools` | Create a stable Pool identity and version 1 |
| `GET /api/v1/agent-pools` | List current Pool versions with cursor pagination |
| `POST /api/v1/agent-pools/{pool_id}/versions` | Publish the next version using `If-Match` |
| `GET /api/v1/agent-pools/{pool_id}/versions/{version}` | Read an exact immutable version |
| `DELETE /api/v1/agent-pools/{pool_id}` | Delete only when no protected references remain |

The versioned definition contains `enabled`, `drain_state`, admission policy,
Pool-wide `concurrency_limit`, placement `fairness_policy`, and
`static_capacity_limit`. An allowlist policy
uses exact operating-system and architecture pairs. Pool deletion returns a
conflict while any Build Configuration, Agent, Lease, or Ready Job references
the Pool.

Provider-neutral `host`, `isolation`, and `virtualization` Jobs require the
explicit `execution_allowlist` admission mode. It combines the Agent platform
allowlist with exact mode, host platform, target platform, and guarantee
grants. The legacy `any` and `allowlist` modes remain valid for v1 placement
but grant no provider-neutral execution target.

```json
{
  "name": "linux-native",
  "definition": {
    "enabled": true,
    "drain_state": "accepting",
    "admission_policy": {
      "mode": "allowlist",
      "platforms": [
        {"operating_system": "linux", "architecture": "amd64"}
      ]
    },
    "concurrency_limit": 4,
    "fairness_policy": "priority_fifo",
    "static_capacity_limit": 8
  }
}
```

A direct Linux Host Pool uses an empty guarantee set and repeats the exact host
platform in the enrollment and execution boundaries:

```json
{
  "name": "trusted-linux-host",
  "definition": {
    "enabled": true,
    "drain_state": "accepting",
    "admission_policy": {
      "mode": "execution_allowlist",
      "platforms": [
        {"operating_system": "linux", "architecture": "amd64"}
      ],
      "execution_targets": [{
        "mode": "host",
        "host_platform": {"os": "linux", "architecture": "amd64"},
        "target_platform": {"os": "linux", "architecture": "amd64"},
        "required_guarantees": []
      }]
    },
    "concurrency_limit": 1,
    "fairness_policy": "priority_fifo",
    "static_capacity_limit": 1
  }
}
```

## 1. Create the Project

```http
POST /api/v1/projects HTTP/1.1
Host: octacity.example.test:8080
Content-Type: application/json
Idempotency-Key: example-create-project

{
  "parent_id": null,
  "name": "Example"
}
```

The response is `201 Created`. Save `resource.id` as the Project identity.

## 2. Publish Pipeline version 1

```http
POST /api/v1/pipelines HTTP/1.1
Host: octacity.example.test:8080
Content-Type: application/json
Idempotency-Key: example-create-pipeline

{
  "project_id": "11111111-1111-4111-8111-111111111111",
  "name": "Release",
  "dag": {
    "nodes": [
      {
        "id": "build",
        "name": "Build",
        "dependency_policy": "all_succeeded",
        "required_capabilities": ["native"],
        "execution": {
          "commands": ["build"],
          "parallel": false,
          "failfast": true
        }
      }
    ],
    "edges": []
  }
}
```

The response is `201 Created`. Save `resource.id`; the initial immutable
Pipeline version is `1`.

## 3. Publish Repository version 1

```http
POST /api/v1/repositories HTTP/1.1
Host: octacity.example.test:8080
Content-Type: application/json
Idempotency-Key: example-create-repository

{
  "project_id": "11111111-1111-4111-8111-111111111111",
  "name": "Source",
  "definition": {
    "vcs_integration_id": "55555555-5555-4555-8555-555555555555",
    "repository_locator": "https://git.example.test/acme/service.git",
    "selection": {
      "allowed_references": ["refs/heads/main"],
      "default_reference": "refs/heads/main",
      "allow_exact_revision": true
    }
  }
}
```

The response is `201 Created`. Save `resource.id`; the initial immutable
Repository version is `1`. Repository responses also include the authoritative
`resource.definition_digest` used to pin this exact definition in Factory inputs.

## 4. Publish Build Configuration version 1

```http
POST /api/v1/build-configurations HTTP/1.1
Host: octacity.example.test:8080
Content-Type: application/json
Idempotency-Key: example-create-configuration

{
  "project_id": "11111111-1111-4111-8111-111111111111",
  "name": "Release",
  "definition": {
    "enabled": true,
    "job_concurrency_limit": 2,
    "repository_id": "33333333-3333-4333-8333-333333333333",
    "repository_version": 1,
    "pipeline_id": "22222222-2222-4222-8222-222222222222",
    "pipeline_version": 1,
    "parameters": {
      "parameters": {
        "profile": {
          "value_type": "string",
          "required": true,
          "default": null
        },
        "publish": {
          "value_type": "boolean",
          "required": false,
          "default": false
        }
      },
      "deny_unknown": true
    },
    "triggers": ["manual"],
    "agent_requirements": {
      "capabilities": ["native"],
      "labels": {},
      "minimum_cpu_millis": 1000,
      "minimum_memory_bytes": 1073741824,
      "minimum_disk_bytes": 10737418240
    },
    "allowed_pools": ["66666666-6666-4666-8666-666666666666"],
    "runtime": {
      "class": "native",
      "operating_system": "linux",
      "architecture": "amd64",
      "immutable_image": null,
      "cpu_millis": 1000,
      "memory_bytes": 1073741824,
      "writable_disk_bytes": 10737418240,
      "timeout_seconds": 3600,
      "network": {"mode": "disabled"},
      "workload_identity_profile": null
    },
    "cache": {
      "namespace": null,
      "read": false,
      "write": false
    },
    "artifacts": {
      "artifact_count": 0,
      "artifact_bytes": 0,
      "report_count": 0,
      "report_bytes": 0,
      "single_output_bytes": 0
    },
    "retry": {
      "max_attempts": 1,
      "retry_on": []
    }
  }
}
```

The response is `201 Created`. Save `resource.id`; the initial immutable Build
Configuration version is `1`.

## 5. Publish the initial Project policy

Send `POST /api/v1/projects/{project_id}/policy-versions` with an
`Idempotency-Key`. The body contains the complete strict policy-directive
document under `policy`. Omit `If-Match` for the initial version; subsequent
publications supply the current policy version as a strong `If-Match` value.
The server assigns the next immutable version and records the mutation, audit
fact, and outbox entry atomically.

## 6. Create a manual Trigger definition

Send `POST /api/v1/trigger-definitions/manual` with an `Idempotency-Key` and a
body containing `configuration_id`, `configuration_version`, `enabled`, and a
bounded, credential-free `definition` object. Secrets and credential handles
must not be embedded in this operator-visible document. The response is `201
Created`; use `resource.id` and `resource.version` in the occurrence request.
Trigger identities are server-owned, so automation does not need a database
bootstrap or a deterministic-ID convention.

Read an exact immutable version with
`GET /api/v1/trigger-definitions/manual/{trigger_id}/versions/{version}`. The
response contains the target Build Configuration, enabled state, definition,
and authoritative creation timestamp.

### Current Project definition discovery

The console discovers current definitions through bounded Project-scoped
collections:

| Method and path | Current resources |
| --- | --- |
| `GET /api/v1/projects/{project_id}/pipelines` | Pipelines |
| `GET /api/v1/projects/{project_id}/repositories` | Repositories |
| `GET /api/v1/projects/{project_id}/build-configurations` | Build Configurations |
| `GET /api/v1/projects/{project_id}/trigger-definitions` | Manual, scheduled, and internal Triggers |

Each collection accepts an exclusive stable-identity `after` cursor and a
`limit` from 1 through 200, and returns `items` plus a nullable `next_cursor`.
Summaries contain only operator-safe metadata. Follow their identity and exact
version through the corresponding version endpoint to inspect immutable
content.

`GET /api/v1/projects` and
`GET /api/v1/projects/{project_id}/children` additionally return
`has_children` on each Project summary. It is computed from visible direct
children before pagination. A false value therefore means that the caller has
no visible child to expand; it does not disclose hidden descendants or require
one probe request per Project.

### Project Build discovery

`GET /api/v1/projects/{project_id}/builds` returns a bounded newest-first page
of Build summaries. It accepts the same exclusive `after` cursor and a `limit`
from 1 through 200, plus optional exact `configuration_id` and `state` filters.
Build `state` is one of `queued`, `running`, `succeeded`, `failed`, or
`cancelled`; the current Attempt state is one of `created`, `running`,
`succeeded`, `failed`, or `cancelled`.
Each item includes the Build and Project identities, selected Build
Configuration and version, normalized cause and creation time, current Attempt
identity, number and state, and the terminal time when present. The collection
does not embed the Attempt DAG, Job events, parameters, or policy snapshot;
follow `GET /api/v1/builds/{build_id}` for the unchanged Build detail contract.

### Global resource search

`GET /api/v1/search` provides the bounded navigation search used by the
operator console and is equally available to headless clients. The required
`query` is normalized and bounded. Optional repeatable `kinds` values restrict
the result to `project`, `build`, `agent`, or `agent_pool`; `after` is an
exclusive scope-bound cursor and `limit` is bounded by the published OpenAPI
schema.

Results contain only a typed resource kind, stable identity, operator-facing
label, and bounded non-secret context. Exact identity matches rank before name
prefix and other normalized-name matches. Authorization visibility is applied
before matching, ranking, pagination, and cursor production. A cursor from a
different normalized query or kind set is rejected rather than reused.

### Operator attention and audit discovery

`GET /api/v1/operator-attention` is a scoped attention projection, not a
general activity feed or personal inbox. The request must include at least one
`build_ids`, `agent_ids`, or `pool_ids` target, or set
`include_critical_conditions=true`. Optional occurrence-time bounds, `after`,
and `limit` remain part of the cursor scope. The newest-first response contains
safe typed warning or critical transitions and optional visible resource
targets. Supplying a target never grants visibility, and the route exposes no
recipient or server-side unread state.

`GET /api/v1/audit-facts` remains the immutable evidence view. It supports the
published actor, operation, target, request-identity, and occurrence-time
filters with cursor pagination. Audit facts describe committed operations;
clients must not infer current authority from them.

## 7. Accept one manual Trigger occurrence

The HTTP idempotency key must equal `deduplication_identity` for a manual
Trigger request.

```http
POST /api/v1/triggers/manual HTTP/1.1
Host: octacity.example.test:8080
Content-Type: application/json
Idempotency-Key: example-release-main-1

{
  "trigger_id": "77777777-7777-4777-8777-777777777777",
  "trigger_version": 1,
  "configuration_id": "44444444-4444-4444-8444-444444444444",
  "configuration_version": 1,
  "deduplication_identity": "example-release-main-1",
  "source": {
    "kind": "reference",
    "value": "refs/heads/main"
  },
  "parameters": {
    "profile": "release",
    "publish": true
  },
  "priority": 50
}
```

The response is `200 OK`. An accepted result contains the Trigger occurrence,
Build, Attempt, and initially ready Job identities. A policy-suppressed result
contains the durable Trigger occurrence identity and creates no queued work.
The server records the command before resolving a mutable reference. If VCS is
temporarily unavailable, the immediate response is the stable `unavailable`
error and a leased worker continues the same occurrence with bounded retries.
Repeating the request while that work is pending does not start a concurrent
resolution. Once resolved, the immutable revision is checkpointed before Build
creation, so retrying a failed Build transaction cannot follow a moved branch;
a completed retry returns the original Build outcome.

### Durable scheduled Triggers

`POST /api/v1/trigger-definitions/scheduled` creates the Trigger and its first
calendar cursor atomically. The request supplies an IANA timezone, a
seven-field cron expression, an explicit `run_once` or bounded `catch_up`
missed-run policy, and the source, parameters, and queue priority used for each
occurrence. `GET /api/v1/schedules/{trigger_id}/versions/{version}` returns the
validated definition and `next_occurrence_at_unix_ms` cursor.

The server claims due schedules in bounded PostgreSQL batches with a process
owner and expiry. A crash leaves the cursor unchanged; after expiry another
replica reclaims the same stable `schedule:<source-time>` occurrence. Trigger
deduplication then replays an existing Build instead of creating another one.

### Source-scoped inter-Build Triggers

An inter-Build dependency is an internal Trigger, not a calendar schedule. The
management contract provides these operations:

| Method and path | Purpose |
| --- | --- |
| `POST /api/v1/trigger-definitions/internal` | Create version 1 |
| `GET /api/v1/trigger-definitions/internal` | List current versions with cursor pagination |
| `POST /api/v1/trigger-definitions/internal/{trigger_id}/versions` | Publish the next version using `If-Match` |
| `GET /api/v1/trigger-definitions/internal/{trigger_id}/versions/{version}` | Read an exact immutable version |

The complete definition names exact upstream and downstream Build
Configuration versions and one terminal upstream outcome. `inherit_revision`
reuses the upstream immutable revision and is accepted only when both
configurations use the same Repository identity and the downstream Repository
allows exact revisions. `resolve_target` instead carries a normal downstream
source selection. The downstream configuration must allow the `internal`
Trigger kind.

```json
{
  "upstream_configuration_id": "44444444-4444-4444-8444-444444444444",
  "upstream_configuration_version": 1,
  "configuration_id": "88888888-8888-4888-8888-888888888888",
  "configuration_version": 2,
  "outcome": "succeeded",
  "source": {"kind": "inherit_revision"},
  "parameters": {"profile": "release"},
  "priority": 50,
  "enabled": true
}
```

Each definition has one upstream and one downstream. Multiple definitions
provide fan-out, while linked definitions form chains such as `A -> B -> C`.
The event-time definition version controls matching, so publishing a disabled
replacement stops later source events without changing occurrences already
accepted. Durable ancestry rejects stable Trigger identities already present
in the chain—even under another version—and enforces the bounded depth limit.

### Unmanaged webhook integrations

`POST /api/v1/webhook-integrations/unmanaged` atomically creates a server-owned
integration and its immutable external Trigger. The response contains a
`callback_url` and secret-free `verification` requirements. It never asks for
provider administration credentials: the operator creates the remote hook and
configures the protected verification material separately under the supplied
logical handle.

```json
{
  "configuration_id": "44444444-4444-4444-8444-444444444444",
  "configuration_version": 1,
  "enabled": true,
  "adapter_id": "github",
  "adapter_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  "verification_material_handle": "secret:webhook-release",
  "verification_headers": ["x-github-delivery", "x-hub-signature-256"],
  "repository_id": "33333333-3333-4333-8333-333333333333",
  "event_kind": "push",
  "parameters": {"profile": "release"},
  "priority": 50
}
```

The public callback is served only on the independently configured
`webhook_bind` listener. It durably stores the exact body and configured header
allowlist, then returns `202 Accepted` with a server-owned delivery identity.
A replica-safe worker sends the receipt to the digest-pinned provider adapter.
Only an authenticated normalized event reaches the Trigger Engine; repeated
provider delivery identities complete as duplicates and cannot create another
Trigger occurrence or Build. Transient adapter failures use bounded retries;
permanent and exhausted failures retain secret-free dead-letter diagnostics.

### Managed webhook integrations

`POST /api/v1/webhook-integrations/managed` atomically creates the same
server-owned integration and external Trigger and queues creation through the
digest-pinned adapter. The request adds an
`administration_credential_handle`; the handle and its resolved credential are
never returned by management REST. The initial response contains the callback
and no registration until the worker has observed one. Later lifecycle
responses may include only the opaque remote registration identity and
normalized `active`, `disabled`, or `missing` state.

The complete provider-neutral lifecycle is available through:

- `POST /api/v1/webhook-integrations/managed/{integration_id}/observe`;
- `POST /api/v1/webhook-integrations/managed/{integration_id}/rotate`;
- `DELETE /api/v1/webhook-integrations/managed/{integration_id}`.

Every operation requires `Idempotency-Key`. Only a leased worker contacts the
provider; request handlers merely validate capability and persist intent. If
the provider applied the operation but its response was lost, recovery reuses
the same integration identity and provider idempotency key. An adapter that does not
advertise a requested optional capability returns the stable
`capability_unavailable` response; unmanaged configuration remains available.
No production GitHub or Gerrit adapter is required by this contract.

## 6. Issue a one-time enrollment credential

The server derives an independent 256-bit enrollment secret from protected
server credential material and the request's idempotency identity. The
response contains the only full copy of the enrollment bearer; protect it
as a credential and never write it to logs.

```shell
curl --fail-with-body -X POST http://octacity.example.test:8080/api/v1/agent-enrollments \
  -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: example-enroll-linux-1' \
  --data '{
    "pool_id":"66666666-6666-4666-8666-666666666666",
    "pool_version":1,
    "expected_platform":{"operating_system":"linux","architecture":"amd64"}
  }'
```

Copy the returned `credential` into the Agent's permission-restricted
`credential_file`. On first registration the server consumes the enrollment
credential atomically and the Agent promotes it in memory to the current
registration credential.

## 7. Run the Agent and follow execution

Validate the installed release with the same service identity and cgroup used
at runtime, then start it through the platform service manager. The complete
Linux Native installation procedure is in [Agent operations](../operations/agent.md).
The protocol sequence is retained in
[the static-Agent transcript](protocols/static-agent-transcript-v1.md).

Read the Build and its latest Attempt:

```shell
curl --fail-with-body http://octacity.example.test:8080/api/v1/builds/BUILD_ID
curl --fail-with-body http://octacity.example.test:8080/api/v1/attempts/ATTEMPT_ID
```

Read one Job and follow its ordered event stream. `after` is the last durable
cursor already observed; `wait_ms` is bounded by the server.

```shell
curl --fail-with-body http://octacity.example.test:8080/api/v1/jobs/JOB_ID
curl --fail-with-body 'http://octacity.example.test:8080/api/v1/jobs/JOB_ID/events?after=0&limit=100&wait_ms=30000'
```

The Attempt response contains the complete materialized DAG. A dependent Job
remains `blocked` until its dependency policy is satisfied, then becomes
`ready` with a newly signed JobSpec. Successful completion of the final Job
makes both the Attempt and Build `succeeded`.

## 8. Cancel or retry a Build

Cancellation and retry are idempotent commands. They require a fresh
`Idempotency-Key` but no request body:

```shell
curl --fail-with-body -X POST \
  -H 'Idempotency-Key: example-cancel-build-1' \
  http://octacity.example.test:8080/api/v1/builds/BUILD_ID/cancel

curl --fail-with-body -X POST \
  -H 'Idempotency-Key: example-retry-build-1' \
  http://octacity.example.test:8080/api/v1/builds/BUILD_ID/retry
```

Cancellation makes unowned work terminal immediately and sends a fenced
cancel directive to current Lease owners. Retry is accepted only for an
eligible terminal Build and creates the next immutable Attempt from the frozen
Build inputs.

## 9. Discover and download Build outputs

Published artifacts and reports are discoverable by logical identity. These
responses preserve Build, Attempt, and Job provenance, logical name, open
report format, media type, exact byte size, SHA-256, and publication time:

```shell
curl --fail-with-body \
  'http://octacity.example.test:8080/api/v1/builds/BUILD_ID/artifacts?limit=50'

curl --fail-with-body \
  http://octacity.example.test:8080/api/v1/artifacts/ARTIFACT_ID
```

Download authority is intentionally short-lived and must be requested when it
is needed:

```shell
curl --fail-with-body -X POST \
  http://octacity.example.test:8080/api/v1/artifacts/ARTIFACT_ID/download
```

The response contains an opaque `get_url` and its expiry. It never exposes an
object-store bucket, physical key, access key, persistent URL, generation, or
ETag. SHA-256 and exact size are the content identity; ETag is not.

## 10. Inspect cache-session authority

Operators can inspect the sessions created for a Build or one exact session:

```shell
curl --fail-with-body \
  'http://octacity.example.test:8080/api/v1/builds/BUILD_ID/cache-sessions?limit=50'

curl --fail-with-body \
  http://octacity.example.test:8080/api/v1/cache-sessions/CACHE_SESSION_ID
```

Diagnostics expose the logical namespace, narrowed read/write permissions,
quota, retention deadline, Lease/registration binding, and the effective
`active`, `revoked`, `expired`, or `fenced` state. They never expose a bearer,
credential digest, Lease fence, L1 scope identifier, or physical cache-store
location. Session authorization itself also returns only a generic rejection
for a wrong namespace, expired or revoked session, stale Lease, or invalid
credential, so it cannot be used to discover another namespace.

## 11. Search redacted Build logs

Search is scoped to one Project and requires an explicit `full_text` or
`literal` mode. Optional Build, Attempt, Job, stream, and inclusive source-time
filters narrow the result without exposing the search or object-storage
implementation:

```shell
curl --fail-with-body \
  'http://octacity.example.test:8080/api/v1/projects/PROJECT_ID/build-logs/search?query=error%5BE0425%5D&mode=literal&build_id=BUILD_ID&stream=stderr&limit=50'
```

Each hit contains a logical chunk identity, Build/Attempt/Job provenance,
stdout or stderr, its contiguous event-sequence range, source time, and a
bounded redacted snippet. Follow `next_cursor` without interpreting it to read
the next deterministic page.

The `freshness` object reports `indexed_through`, authoritative
`committed_through`, and `caught_up`. An empty page with `caught_up: false`
does not prove that no committed log matches; repeat the search after indexing
catches up. Regular-expression mode is intentionally unsupported.

## 12. Inspect and hold a Build Result

Read the immutable automatic-retention deadlines, current logical visibility,
and latest whole-Result hold:

```shell
curl --fail-with-body \
  http://octacity.example.test:8080/api/v1/builds/BUILD_ID/retention
```

Place an idempotent permanent hold by omitting `expires_at_unix_ms`, or provide
an absolute Unix-millisecond expiry for a time-bounded hold:

```shell
curl --fail-with-body -X POST \
  http://octacity.example.test:8080/api/v1/builds/BUILD_ID/retention/hold \
  -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: incident-42-hold' \
  --data '{"reason":"incident evidence","expires_at_unix_ms":1798761600000}'
```

Release it using the returned positive hold `version` as the entity
precondition:

```shell
curl --fail-with-body -X POST \
  http://octacity.example.test:8080/api/v1/builds/BUILD_ID/retention/hold/release \
  -H 'Idempotency-Key: incident-42-release' \
  -H 'If-Match: "1"'
```

The hold protects metadata, logs, artifacts, and reports together but does not
change their original deadlines. Releasing or expiring an overdue hold makes
the Result eligible for the next retention pass. A hold cannot revive a Result
after deletion has begun, and retained bytes continue to consume their normal
quota. See [Server production operations](../operations/server.md) for capacity,
rotation, alerting, and incident procedures.

Use `/api/v1/openapi.json` as the authoritative schema inventory. Mutable VCS
revision resolution is implemented by its later feature task.

## Agent inventory and Pool assignment

The management contract exposes `GET /api/v1/agents`, optional exact
`pool_id` filtering on that collection, `GET /api/v1/agents/{agent_id}`, and
`GET /api/v1/agent-pools/{pool_id}` for the current immutable Pool version.
Each Agent has exactly one `pool_id` and `pool_version`, a normalized status,
validated inventory, a separate static-capacity projection, and
`last_seen_at_unix_ms`; there is no synthetic unassigned state. Agent detail
also carries an optional bounded current-execution projection identifying the
active Build, Attempt, Job, and lease state without a fence or credential.
These are capacity and execution facts, not a browser-side scheduling
compatibility decision.

An idle Agent can be moved with `POST /api/v1/agents/{agent_id}/pool`. The body
contains only `pool_id`; `Idempotency-Key` is required and `If-Match` carries
the current Agent version. The server resolves the destination Pool's current
version atomically, checks its admission policy and static capacity, revokes
the old registration, and leaves the Agent offline until its next enrollment.
An Agent that owns an active, cancellation-requested, or drain-requested Lease
cannot be reassigned.

Drain an Agent with `POST /api/v1/agents/{agent_id}/drain`, an
`Idempotency-Key`, and the current version in `If-Match`:

```json
{"mode":"graceful"}
```

`graceful` prevents new placement and makes the current Lease heartbeat return
`drain`; `forced` makes it return `cancel`. Publishing a Pool version with
`graceful_drain` or `forced_drain` applies the same directive atomically to all
current Leases in that Pool. A draining Agent remains ineligible for placement,
including after re-registration.

## Optional Factory management

Factory routes use the same request correlation, authorization and mutation
contracts as ordinary management. Published choices come from the trusted Project
and deployment capability catalogue; enabling Factory does not enable an adapter
by discovery alone. Without installed Factory capability, ordinary CI/CD remains
available and Factory publication/admission reports capability unavailability.
An exact mutation replay returns its original result before resolving current
catalogue or mutable source state again.

The [Factory operations journey](../operations/factory.md#admit-and-follow-one-work-item)
connects publication, Artifact-based manual intake, bounded diagnostics and
guarded controls. The current API does not install the separately proposed
direct-text quickstart, Work discussion card, external ticket poller or Reporter.
Their future adapters must preserve this same admission and control authority.

| Method | Path under `/api/v1` | Purpose |
| --- | --- | --- |
| GET | `/projects/{project_id}/factory-configuration-choices` | Bounded visible choices; optional `kind`, `after`, `limit` |
| POST | `/flow-data-schemas/validate` | Normalize a Project-scoped bounded data schema without publication |
| POST | `/flow-definitions/validate` | Validate a typed root and resolve exact published subflows |
| POST | `/flow-definitions` | Publish version one of an immutable Flow root |
| POST | `/flow-definitions/{id}/versions` | Publish the next Flow version with `If-Match` |
| GET | `/flow-definitions/{id}` | Read the current published Flow |
| GET | `/flow-definitions/{id}/versions/{version}` | Read an exact published Flow version |
| GET | `/projects/{project_id}/flow-definitions` | Page visible current Flow roots |
| POST | `/factory-configurations/validate` | Resolve a candidate and return safe validation diagnostics |
| POST | `/factory-configurations` | Publish Factory Configuration version one |
| POST | `/factory-configurations/{id}/versions` | Publish its next version with `If-Match` |
| GET | `/factory-configurations/{id}` | Read the current configuration |
| GET | `/factory-configurations/{id}/versions/{version}` | Read an exact configuration version |
| GET | `/projects/{project_id}/factory-configurations` | Page visible current configurations |
| POST | `/projects/{project_id}/factory-work` | Admit bounded provider-neutral manual Work |
| GET | `/factory-runs` | Global visible Run collection |
| GET | `/factory-runs/{factory_run_id}` | Read a visible Run and its strong version ETag |
| GET | `/factory-runs/{factory_run_id}/{collection}` | Page safe immutable diagnostic records |
| GET | `/projects/{project_id}/factory-runs` | Project-scoped visible Run collection |
| GET | `/factory-phase-ready` | Visible ready entries for an exact `policy_digest` |
| GET | `/projects/{project_id}/factory-phase-ready` | Project-scoped ready entries for that policy |

Create/replace/admission commands require `Idempotency-Key`. Replacement also
requires a strong current-version `If-Match` and retains prior immutable versions.
A changed replay intent conflicts; an exact replay preserves the original resource
and resolved base. Validation allocates no version and commits no lifecycle fact.
Use returned IDs and versions rather than assuming a generated logical Flow or
node name. The generated OpenAPI document defines the closed request grammar.

A Flow draft has `root`, `limits`, `data_schemas` and optional `pools`. Root nodes
use arbitrary logical keys and the closed technical primitive vocabulary. Select
nested `subflow_call` definitions from visible published versions and retain their
exact `id/version/digest`. Publication resolves the reachable closure, rejects
recursion, digest drift, malformed nodes and incompatible graph/data contracts,
and computes the root digest. A Factory Configuration contains the resolved
`FactoryFlowConfiguration` closure, together with its admission policy, hard
budget, WIP limits, permission ceiling and enablement flag.

Select exact references from their technical choice category. Plugins, executable
and tool grants use `node_capability`; gate/data-handling policies use
`execution_policy`; Build model/tool bindings use `decision_signal_model` or
`node_capability`. Secret and workload identity profiles are logical references,
never credential values. Plugin/policy parameters are bounded extension data;
objects resembling an immutable reference do not acquire authority from their
field names. Their selected adapter validates the parameter contract before effects.

`POST /flow-data-schemas/validate` accepts `project_id`, a logical `identity`,
`version` and the closed `shape` grammar. It returns `FactoryFlowDataSchema`,
including the content-derived reference. It uses Flow-authoring authorization,
checks Project visibility, allocates no publication/version and writes no audit
or lifecycle fact. Callers supply no digest.

Flow validation preserves its normalized `closure`, `limits`, `data_schemas` and
optional `pools`, and adds optional `diagnostics` in the
`FactoryFlowDefinitionValidation` response. Diagnostics are computed by the
application from the resolved graph; remove them when composing a
`FactoryFlowConfiguration` input. Configuration details additionally expose
optional `pool_policy_digests`, keyed by the declared pool name. These identities
come from the server-owned policy; clients must not reconstruct policy hashes.

Configuration validation returns `configuration` and `diagnostics`. Diagnostics
contain `errors`, `unavailable_references` (field pointers only), required node and
Agent capabilities, required backend enforcement categories, `effective_permissions`
per exact definition/node, and stable warning codes. The warning
`agent_local_permissions_resolved_at_dispatch` means the displayed Flow ceilings
can be narrowed again by Agent-local grants. Invalid definitions return the usual
safe error envelope with optional `diagnostics`; unknown and hidden choices are
indistinguishable and never expose catalogue contents. Decode errors use field
pointers relative to the submitted `definition`. Resolved graph errors carry an
exact `definition` reference and optional logical `node` key; their `field` pointer
is relative to that binding, so canonical sorting never changes the editor target.

Choices may include deployment-declared `metadata`: supported `node_kinds`,
`signal_purposes`, `enforcement` categories and typed `compatible_choices` aliases.
Permission-ceiling choices can additionally declare a bounded
`permission_declarations` set for guided selection of hosts, mounts, exact
commands and output kinds. The set is omitted when any capability or credential
reference is unavailable under the reader's choice visibility; a visible preset
cannot disclose a hidden dependency. Selecting these declarations requests
permissions and never grants execution authority.
Every compatibility alias is filtered through the same Project visibility before
publication. Missing metadata means compatibility is undeclared. These bounded
hints never grant permissions or replace server-side exact contract validation;
provider options, credentials and raw payloads are absent.

The existing `factory-authoring-capabilities` response additionally includes
`decision_signals` when installed routing contracts are available. Each entry
contains an alias, an exact `policy` reference (identity/version/digest), the
runtime action (including its complete installation pin), canonical input and
finite outcome schemas, and required permission declarations. These descriptors
are derived from the installed runtime binding, independently of published Flows;
there is no second schema/action declaration to maintain. Entries are filtered by Project choice
visibility, including the action's `node_capability` and permission dependencies.
A routing policy reference with multiple retained bindings in the same Project
has no authoring entry; array order does not resolve ambiguity. Its execution
bindings remain installed for admitted Runs.
Private connector plans, provider credentials and raw provider requests are not
returned. Generic choice discovery omits this descriptor. Selecting it requests
access; ordinary publication, admission and execution still validate the exact
installed action and enforce authoritative ceilings.

Flow Definition details may include `native_gate_policies`: exact immutable
references recognized by the server's built-in gate contract in that published
closure. Native gates require no deployment alias. Clients must match the whole
reference and must not infer native support from a policy or node name. The
`FactoryFlowValueSchema` and `FactoryFlowValueMapping` schemas publish their
core-owned nesting limits as `x-max-depth` for bounded generated editors.
The `externally_tagged` data shape describes finite typed alternatives without
changing their existing JSON encoding. For example,
`{"type":"externally_tagged","variants":{"Ready":null,"RetryAfter":{"type":"integer","minimum":1,"maximum":10}}}`
accepts the unit string `"Ready"` or the single-key object `{"RetryAfter":3}`.
Unknown tags, multiple keys and incorrect payload shapes are rejected. Tag names
are case-sensitive data labels, bounded to 128 UTF-8 bytes and 64 alternatives;
they do not change the rules for Flow or node identifiers. Payload shapes share
the existing depth and encoded-schema limits. OpenAPI publishes the name and
count bounds for editors; immutable schema digests bind every alternative.

Run filters are `configuration_id`, `source`, `state`, `decision`, `delivery_state`,
`admitted_from_unix_ms` (inclusive) and `admitted_before_unix_ms` (exclusive).
Decision filters refer to authoritative dispositions, independently of advisory
Decision Signals. Delivery filters refer to the current exact candidate. The
`diagnostics` object includes exact base/candidate, bounded active node/attempt
identities, `active_node_count`, current budget `usage/limit`, candidate-bound
`latest_decision` and `delivery`, and escalation identity. Optional facts are null
until a verified owner result retains them. For a failed outcome that explicitly
permits public disclosure and uses a recognized report contract,
`diagnostics.completion.public_check_failures[].command` can include a check
command redacted by its producer. Run summaries omit task text, worker invocation
commands, prompts, findings, connector targets and private provider links.

Discovery collection limits are `1..200`. `total` counts visible matching items before
continuation. Run cursors encode exclusive admission-time/ID positions in newest-first
order. Flow/configuration cursors encode publication/creation positions. Choice
cursors belong to their Project; phase-ready cursors belong to an exact policy and
include its deterministic priority tuple. Treat them as opaque and keep the same
Project, filters and policy for continuation. Concurrent newer inserts do not
reappear on a later page. Empty visible pages return no continuation.

Run diagnostic collections are `profile-selections`, `work`, `flow-runs`, `workflow-cycles`,
`node-attempts`, `node-completions`, `node-stops`, `builds`, `calls`,
`decision-signals`, `changesets`, `evidence`, `review-plans`, `assessments`,
`decisions`, `budgets`, `escalations`, `delivery`, `promotion`, `reporting` and
`audit`. They accept `limit=1..100` (default 50) and an opaque `after` cursor
bound to the exact Run and collection. Responses contain `items` and
`next_cursor`, without a history-wide count. Records advance by immutable identity;
both Run and owning Project visibility are checked before reading a child page.

Calls describe external node invocations. Build-backed invocations also expose
frozen task, context, permission and binding digests; other invocations have a null
profile. Nested call relationships appear in Flow Run parent identities. Node
completions describe verified declared outcomes; stop receipts describe confirmed
execution failure or cancellation. Worker ownership remains private. An explicitly
public admitted outcome can expose the original `public_result` under
`output_schema`. The `output_digest` identifies the retained record. For public
classified Delivery results, `node-completions` also returns `check_diagnostics`
with the same typed status, preparation failure and check rows as the Run
summary. Use that field to explain why the checks blocked the Run. A HumanGate
cancelled without an external process has no stop receipt.

A confirmed execution failure puts the Run in `stopped`, rather than `waiting`.
`waiting` means an operation or configured choice is still pending. `stopped`
retains the original Run reservation until an authorized retry or cancellation;
it neither accepts a failed result nor selects a business outcome. A retry still
requires the original node policy and remaining budget. Older waiting failures
are reconciled from their retained stop receipts without another Build or usage
charge. Console shows the stopped state and the available operator actions.
The optional `diagnostics.execution_failure` identifies the latest unresolved
failed attempt and its ordinary Build. When a decoded result is rejected, the
receipt retains safe `rejection` metadata: schema mismatch, or the field path
and expected/actual UTF-8 byte counts. Rejected content is never exposed through
this projection. Older receipts may have no detailed rejection metadata.
Console shows the explanation in the Run overview with a link to that attempt.

Flow string bounds are UTF-8 byte counts. Native model schemas describe these
byte bounds explicitly; JSON Schema `minLength`/`maxLength` alone count Unicode
characters. The unchanged Flow validator rejects oversized decoded values;
results are never silently truncated to fit.
The native provider uses a conservative character allowance of one quarter of
the byte maximum, reserving room for four-byte characters. Tight minimum/maximum
intervals use an ASCII-only provider shape instead. These generation constraints
do not alter the pinned Flow schema or acceptance of retained valid results.
Both character and byte allowances are stated in the model contract. Prose
must be rewritten to fit as complete words and sentences, preserving requested
facts rather than clipping a longer conclusion.

Domain records originate in verified owner facts, never inferred from outcome or
node names. Evidence and review records expose identities, digests and bounded
classifications rather than protected test material, criterion bodies or findings.
Decision Signal records retain provider/model/question-set/input/policy provenance
and explicitly separate signal consumption from authoritative Decisions. Promotion
records omit measurements; reporter records omit connector targets. Audit records
retain operation and correlation digests without raw actor or request identities.

Decision facts can include `explanation`: `plan_id`, bounded `assessment_ids` and
`signal_receipt_ids`, typed `reasons`, `input_digest`, `policy_version` and
`policy_digest`. These links explain rework without exposing evaluator findings.
Older retained facts may omit the explanation; clients must treat it as unavailable.
Record input bindings select `view: "payload"` or `view: "metadata"`; neither view
permits unrestricted access to another node's frozen input.

The phase-ready response omits frozen inputs, dependencies and full histories.
It is an observation of retained ready entries; claiming or selecting Work belongs
to the separate fenced worker contract. Reading it does not take worker Run locks.

Factory operator commands require `Idempotency-Key` and the strong `If-Match`
returned by Run detail. Their paths are relative to `/api/v1`:

| POST path | Body | Operation ID |
| --- | --- | --- |
| `/factory-runs/{factory_run_id}/cancellations` | `{}` | `cancelFactoryRun` |
| `/factory-runs/{factory_run_id}/nodes/{node_attempt_id}/retries` | `{}` | `retryFactoryNode` |
| `/factory-runs/{factory_run_id}/nodes/{node_attempt_id}/responses` | `outcome`, `value` | `submitFactoryNodeResponse` |
| `/factory-runs/{factory_run_id}/nodes/{node_attempt_id}/requests` | `operation`, `disposition`, `reason` | `confirmFactoryNodeOperation` |

Use the retained Node Attempt identity and a declared human outcome. The server
resolves the response schema from the immutable admitted closure. A HumanGate may
declare `operator_requests`, containing a technical `operation` (`escalation`,
`delivery`, `promotion`) and a map from supported dispositions to declared outcome
keys. Escalation permits `acknowledge`, `resume`, `abort`; delivery and promotion
permit `confirm`. Publication validates each response schema against the
emitted `operation/disposition/reason` object. Reason is nonempty and bounded to
4 KiB. Generic responses cannot bypass a bound operator contract.

Commands record intent; the common fenced Flow owner commits execution outcomes.
They cannot supply lifecycle state, candidates or successful execution receipts.
Cancellation targets the Run; other commands authorize the exact Node Attempt.
All require owning Project visibility before mutation. Obsolete cycles and resolved
attempts conflict, and retry eligibility follows the admitted execution policy.
An exact replay returns the original receipt even after later progress; changed
intent or version conflicts. Server timestamps and request correlation do not
change replay identity or append another audit fact. Responses retain correlation
headers and a safe receipt with the accepted Run version and ETag.

The executable headless example is `server/app/tests/factory_rest_journey.rs`.
Its client discovers paths and validates JSON through the released OpenAPI document;
only deployment execution adapters are deterministic fixtures. PostgreSQL, runtime
workers, authorization, management routes and Flow ownership remain real.
The nested child exercises the supplied eligibility and classification contracts
with configured deterministic rejection and review routes. The client checks
their retained schema references through completion diagnostics before responding
to the human gate.
With disposable PostgreSQL and object storage configured through
`OCTACITY_POSTGRES_URL` and `OCTACITY_MINIO_ENDPOINT`, run:

```sh
CARGO_INCREMENTAL=0 cargo test -p octacity-server \
  --test factory_rest_journey --test postgres_runtime -- --ignored
```

The ordinary journey runs with Factory disabled and enabled but unused. The
shared storage fixture uses bucket `octacity-artifacts` and test credentials
`octacity` / `octacity-secret`; it does not connect to a real forge or deployment.


## Project Issue workflows

Business workflows have their own provider-neutral Project-scoped routes for
bounded discovery, validation, immutable publication, retained reads and exact
default selection. They require no Factory or integration setup. See
[Issue workflow contracts](issue-workflows.md#management-rest-v1) for request
shapes, separate workflow/default ETags, authorization and replay semantics.


## Manual Issues and explicit business moves

The server exposes provider-free Issue creation, dedicated no-store current and
retained requirements reads, content edits, bounded visible summaries/revisions,
direct move review, preconditioned transitions/status history and explicit
workflow adoption. Paths remain scoped by the owning Project. See
[Issue REST contracts](issues.md#management-rest-v1) for the complete route table,
closed input grammar, separate rights, exact replay and cursor/precondition rules.
These endpoints do not start or control Factory Runs; existing Run and Build
commands retain their original request bodies and authorization targets.


Issue-owned operator discussion uses `POST .../issues/{issue_id}/comments` for
idempotent plain-text append and `GET .../issues/{issue_id}/comments/{comment_id}`
for an independently authorized no-store body read. Append receipts, audit and
queue payloads contain metadata only; comment text grants no execution, approval
or Context authority. See [operator discussion](issues.md#operator-only-discussion)
for closed schemas, bounds, permissions and recovery behavior.


Issue activity uses `GET .../issues/{issue_id}/timeline` for safe merged references
and `GET .../issues/{issue_id}/results?work_id=...&collection=...` for an exact
associated execution collection. Both are bounded, read-only and no-store;
continuations bind current visibility/security and original observations. Result
coverage distinguishes partial, stale and unavailable without an acceptance
verdict. See [activity and result observations](issues.md#bounded-activity-and-result-observations)
for page bounds, Source freshness, Run version fencing and independent content
permissions.


Exact Issue execution journals use
`GET .../issues/{issue_id}/executions/{request_id}/journal`, `/journal/events`
and `/journal/events/{sequence}`. Hierarchy pages reuse existing diagnostic
collections and Run version fencing; Job event pages reuse original durable
sequences with scoped reconnect cursors, explicit gaps and separate safe facts.
Event bodies require an independent exact-sequence read. All three routes and
the common Job-event reader return no-store. See
[execution journal reads](issues.md#exact-execution-journal-reads) for bounds,
current visibility checks, measurement availability and generated contracts.

### Project AI-agent role/profile contracts

The Factory Project API now includes role/profile current catalogs and exact
version reads, exact release templates and independent copies, side-effect-free
validation, installed compatible capability discovery, atomic
`factory-role-publications`, and `factory-skills` import/catalog operations.
These reuse existing Project View/Admin/Delete authorization and immutable publication;
they are independent of enrolled CI/CD workers and Decision API installation.
Console **AI agents** (`AI-агенты`) reuse these Role identities and own profiles;
there is no AI-worker enrollment endpoint. Role content includes name, uploaded PNG avatar,
description, ordered shared instructions, exact shared skill references and concurrency.
Optional avatar/skills fields preserve old omitted-field digests. Profiles carry exact
runtime/model/thinking, additional instructions, explicit environment and
CLI settings, authorized MCP/integration bindings, tools and resource ceilings.
Dedicated detail reads expose editable content with no-store; generic catalogs
and audit omit instructions, environment values, CLI contents and skill bytes.

Runtime settings reuse the same Project handlers. The Admin-only bounded
`GET /api/v1/projects/{project_id}/factory-runtime-choices` catalog exposes installed
support and environment names, without values or secret locators. Integration
selections reuse the existing authorized Connection/resource/Project-access APIs.
`GET .../factory-runtimes/{alias}` returns optional current `settings` under Project
View; `/versions/{version}` reads an exact retained revision. Admin-only
`POST .../factory-runtimes/{alias}/validate` reviews a complete `definition` and
`expected_version` without publication. `POST .../factory-runtimes/{alias}` saves
that body with `Idempotency-Key`; the body revision is the precondition, with null
or omission meaning create only. Stale revisions return 412 and conflicting key
reuse returns 409. An original retry recovers its original receipt after later
updates under current authorization. Content/setup responses use no-store; reads,
validation and save perform no model discovery, MCP connection check or workload
execution. See [Runtime operations](../operations/factory.md#reviewed-project-runtime-settings)
for the shared bounded schema and independent execution limits.

`DELETE /api/v1/projects/{project_id}/factory-roles/{role_id}` requires Project
Delete authority, `Idempotency-Key` and a strong `If-Match` for the displayed role
version. The no-store receipt contains `disposition`, the exact `role` reference
and `deleted_at`. Deletion atomically retains a tombstone, receipt, audit and outbox
using the same Project lock as publication. Stale versions return 412; a replay
returns the original receipt under current authorization. Current role/profile
catalogs and current-alias reads exclude the agent; authorized exact-version reads
remain available. New publication cannot resurrect it. New automatic/reserve choices
fail common candidate qualification, and live manual controls reject a deleted role
under the same Project fence. Existing Run history and accepted Builds are unchanged.

Installed compatibility and executable support are separate from publication.
`factory-profile-capabilities` exposes installed schemas and approved runtime choices.
An exact capability read also returns optional plugin-owned `model_catalog` metadata
with availability, manual-entry support and per-model parameter schemas. Suggestions
are advisory; `model_identifier` retains an explicitly selected opaque model name.
`POST /api/v1/projects/{project_id}/factory-profile-capabilities/{alias}/refresh`
requires Project Administer authority and returns the same no-store capability detail.
It performs bounded discovery only, preserves a previous usable catalog on failure,
and never publishes profiles or starts a workload. Ordinary reads and validation
perform no discovery; validation rejects settings outside the installed contract
without contacting a provider. Importing
a folder through `factory-skills` retains its reviewed regular files as one bundle
and returns an exact reference. Reimport and profile adoption are separate explicit
commands. The Console preserves the open in-memory AI-agent draft during import.
`GET /api/v1/projects/{project_id}/factory-skills/{identity}/versions/{version}`
requires the exact `digest` query value and returns the retained file inventory.
Optional `path` expands one member as a verified UTF-8 preview up to 64 KiB,
requiring current Artifact download authority; binary/large files have null text.
These dedicated responses use no-store and never execute file content.
See [Factory operations](../operations/factory.md#project-roleprofile-http-authoring-and-safe-selection-history)
for paths, request shapes, byte limits and replay/precondition semantics. OpenAPI
is the authoritative bounded schema and authorization inventory.

Manual Factory admission adds an optional `profile_overrides` array. The exact
live choice endpoint is
`POST /api/v1/factory-runs/{factory_run_id}/profile-selections/{input_digest}`
with `profile`, a strong `If-Match` and `Idempotency-Key`. It returns the ordinary
`FactoryRunControlResponse`, representing durable intent. Missing preconditions
are 428 and stale/competing/post-commitment choices are 409. Replays reauthorize
and retain the original receipt. Diagnostic `profile-selections` pages carry only
safe history and current eligible references, never executable or provider content.
Existing static admission/read contracts remain valid without role configuration.
Skill import returns only the exact immutable reference in `bundle` and the
original `published_at`, including on replay; `bundle` is directly usable as a
skill catalog selection. Profile definitions may declare `thinking_parameter`,
the installed-approved key of their existing scalar reasoning setting. Generic
diagnostics expose only that setting's display text as `thinking_level`, never the
remaining model parameters. Profiles without the optional annotation remain
unchanged and report null thinking metadata.

### Factory definition deletion

`DELETE /api/v1/projects/{project_id}/flow-definitions/{flow_definition_id}` and
`DELETE /api/v1/projects/{project_id}/factory-configurations/{factory_configuration_id}`
require the ordinary Project delete authority, `If-Match` with the reviewed current
publication version and `Idempotency-Key`. A 200 `DeleteFactoryDefinitionResponse`
contains disposition, Project, kind, ID and original deletion time; responses use
`Cache-Control: no-store`. Wrong ownership returns not-found, stale versions return
412 and a Flow referenced by a current Configuration returns conflict. Deletion
removes new-use discovery and publication/admission, retaining exact versions,
existing Runs and their frozen inputs. Configuration deletion does not delete its
shared Flow. An exact security-scoped replay returns the original receipt.

Fresh admission additionally checks all identities in the selected Flow closure,
including older Configuration versions; fresh Flow publication rejects removed
subflows. Historical exact reads and original accepted-request replay retain their
existing behavior. Draft validation reports unavailable nested Flow references
before publication; the store repeats the availability check under transaction
locks to fence concurrent deletion.
