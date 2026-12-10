# Deferred server extension seams

This document records where later integrations attach without making them part
of the v1 product. It is an architecture contract, not an implementation
schedule. The first release does not compile, configure, advertise, or require
any adapter described here.

An extension earns a production crate only when one delivery slice includes
real behavior, configuration, composition-root wiring, failure classification,
readiness or capability semantics, and contract tests. A package containing
only traits, placeholder types, or an unused SDK is not a seam and must not be
created. Provider-neutral interfaces remain with their current owner until an
implementation needs a process or infrastructure boundary.

## Boundary map

| Deferred capability | Existing stable seam | Future adapter responsibility | Types that must remain private |
| --- | --- | --- | --- |
| Operator authentication | Management API boundary before `octacity-server-application` dispatch | Authenticate the request, resolve a stable operator actor and claims, and enforce the configured entry policy before a command or query reaches its handler | Sessions, tokens, cookies, provider claims, and authentication-library types |
| LDAP and TOTP | Future operator-identity port behind the same authenticated management boundary | LDAP bind/search and TOTP enrollment or challenge verification; return only a provider-neutral actor and bounded assurance facts | LDAP entries and filters, TOTP seeds and recovery material, directory SDK errors |
| GraphQL | Typed commands, queries, handlers, and projections in `octacity-server-application` | Own the schema, request bounds, pagination, transport error mapping, and DTO-to-application translation as a sibling of REST | Resolver context, schema, GraphQL input/output, and library error types |
| Kafka and NATS | Transactional outbox plus durable PostgreSQL worker claims | Deliver notifications or wake workers after committed state exists; acknowledge only according to the durable outbox contract | Broker clients, topics or subjects, offsets, consumer groups, headers, and broker delivery objects |
| Managed GitHub and Gerrit | `octacity-webhook-provider-protocol`, `octacity-vcs-protocol`, and their verified process hosts | Implement provider authentication, webhook lifecycle, revision resolution, and bounded repository reads behind an operator-pinned executable digest | SDK payloads, installation tokens, provider credentials, rate-limit responses, and provider error types |
| Secret stores | Logical references and short-lived grants in `octacity-server-secrets` | Resolve a configured logical reference, apply provider policy, and return the smallest scoped, expiring, zeroizing grant | Provider credentials, raw configuration objects, secret versions, leases, and SDK response types |
| Additional execution providers | Provider-neutral `host`, `isolation`, and `virtualization` execution contract on the Agent | Advertise honest platform and guarantee capabilities, enforce the requested mode, supervise the workload, measure usage, cancel it, and clean it up | Hypervisor, container, VM, image, socket, and provider configuration types |
| Dynamic infrastructure provisioning | `octacity-agent-provisioning-protocol` | Run a verified adapter host and durable reconciler for idempotent provision, observe, terminate, bootstrap, retry, and recovery | vSphere, Proxmox, cloud, image, network, machine, and provider SDK types |

## Cross-cutting rules

Every later adapter follows the existing dependency direction:

```text
transport or process adapter -> application/core port or versioned protocol
composition root             -> selected concrete adapter
core/application             -X-> provider SDK or provider representation
```

The following rules apply to all eight seams:

- The provider-neutral side owns bounded inputs, stable outcomes, cancellation,
  and classified failures. The adapter owns SDK translation and diagnostics.
- Configuration selects an installed adapter explicitly. Discovery alone never
  enables a capability, weakens admission, or makes readiness depend on it.
- Credentials cross the seam only as protected handles or short-lived grants.
  Raw credentials, tokens, TOTP seeds, and secret values cannot enter durable
  Build state, JobSpec, REST or GraphQL output, audit metadata, logs, or metrics.
- Provider names and SDK types cannot enter Project policy, Pipeline, Build,
  Attempt, Job, Agent, Pool, Orchestrator, Placement Scheduler, or shared wire
  contracts. Those contracts express required behavior and guarantees.
- An optional configured adapter reports unavailable capability independently.
  It becomes a process-readiness dependency only when an operator explicitly
  configures it as mandatory for that process.
- Correctness remains durable and replayable. A broker notification, process
  wake-up, SDK callback, or in-memory timer is never the authoritative fact.
- Each adapter receives failure, timeout, cancellation, replay, credential
  redaction, and cleanup tests before the composition root can advertise it.

## Seam-specific constraints

### Operator identity and management transports

V1 management remains an explicitly acknowledged trusted-network interface;
it must not imply an authenticated operator. Later authentication wraps the
management adapter before application dispatch and supplies the audit actor.
It does not add authentication branches to domain commands.

LDAP and TOTP are mechanisms behind an operator-identity port, not attributes
of a Project or Build. A future identity implementation may combine mechanisms,
but application handlers receive only a stable actor identity and bounded
authorization facts. Secret enrollment material never crosses that port.

GraphQL is a sibling transport to REST. Resolvers call the same application
commands and queries and cannot read SQL adapters, object storage, provider
hosts, or domain persistence directly. REST and GraphQL may evolve their own
versioned DTOs without turning either representation into an application type.

### Brokers and managed source integrations

Kafka or NATS may transport committed outbox entries and disposable wake-ups.
PostgreSQL sequence, idempotency, claim, fencing, and retry state remains the
source of truth. Losing, duplicating, or reordering a broker message can delay
work but cannot invent or erase accepted work.

GitHub and Gerrit implementations run behind the existing verified webhook and
VCS process protocols. Their SDK models are translated inside the adapter
process. The server sees exact bounded webhook bytes, normalized authenticated
events, immutable revisions, bounded repository data, credential handles, and
classified outcomes. Adding a provider cannot add provider cases to application
commands or bypass the durable webhook retry state.

### Secrets, execution, and capacity

A secret-store adapter implements the existing secret-provider port. It may
prefer delegated access and provider leases over returning bytes. If values
must be read, they live only in scoped zeroizing grants and are never persisted.

An additional execution provider implements an existing execution mode; a
provider name is backend identity, not a new mode. It can be advertised only
after the released-machine contract proves its platform identity, filesystem,
network, process, resource, image-integrity, cancellation, accounting, and
cleanup claims. Unsupported guarantees cause admission rejection, not fallback
to a weaker backend.

Dynamic infrastructure provisioning remains separate from placement. A future
reconciler may change the inventory of registered Agents, but it cannot create
a Lease, assign a Job, or inject provider objects into scheduling. Its durable
desired state, idempotency keys, observed state, retry claims, and bootstrap
records must survive process restart. With no configured production adapter,
the capability stays unavailable while static placement and readiness remain
unchanged.

## V1 dependency evidence

`tools/check_architecture.py` enforces the compiled boundary from Cargo
metadata. API, application, core, shared, and protocol layers retain narrow
per-layer dependency allowlists. Composition, infrastructure, Agent, CLI, and
test packages use a reviewed v1 external-package inventory because those layers
legitimately select concrete implementations. The check also rejects known
operator-authentication, LDAP/TOTP, GraphQL, Kafka/NATS, GitHub/Gerrit,
secret-store, and deferred execution or provisioning SDK families in every
layer.

Consequently, a new external package name cannot enter an implementation-owning
layer silently, while a named deferred SDK cannot be approved accidentally by
another layer rule. Moving an extension into production requires an explicit
architecture-policy change together with its implemented vertical slice; an
empty crate or unused dependency is not acceptable evidence.

Trusted ChangeSet capture and the Microsandbox execution adapter have
package-specific `dunce` exceptions. They use it to pass canonical Windows paths
to Git and the Microsandbox mount builder in the drive-path form those interfaces
accept.
Version 1.0.5 was already locked, has no dependencies and offers Apache-2.0,
MIT-0 or CC0-1.0 licensing. Its `simplified` function performs no I/O and retains
verbatim paths when removing the prefix could change their meaning. Ownership and
workspace-boundary validation still use native canonical paths. This exception
is confined to those two adapters by the architecture contract tests.

The `octacity-execution-microsandbox` adapter has a package-specific
`microsandbox-image` exception. It uses the image error enum from the pinned
Microsandbox SDK (both crates are locked to 0.7.15) to distinguish cache misses,
registry failures, integrity failures and local cache errors. These become
provider-neutral execution preparation causes; SDK types do not cross the
execution port. This package is already a transitive dependency of the SDK;
the exception adds no library or version to the lockfile. Other Agent adapters,
server composition, infrastructure, application, core and shared packages do not
inherit this permission. Architecture regressions check the real adapter's
Cargo metadata and reject the same dependency outside its owner.

### Factory result discovery facts

A trusted `FactoryFlowActionPlugin` may return optional `FlowDiscoveryFacts` in
its observation. Construct these from a verified exact candidate, ChangeSet,
Evidence Manifest, Evaluation Plan, Assessment, Decision Signal receipt,
authoritative Decision, delivery attempt, escalation, promotion observation or
reporting attempt. The common owner binds them to the Work
subject and includes them in the result digest and fenced completion. Provider JSON,
Decision Signal recommendations, arbitrary outcome keys and plugin parameter field
names cannot become discovery authority. The facts do not drive Flow interpretation.

Emit candidate facts for explicit verified publication. Decision and delivery facts
carry their own exact subjects; a late receipt cannot replace a newer candidate.
Discovery projects only IDs, exact subjects, provenance digests and closed
classifications. Installed extensions must explicitly emit verified facts for their
diagnostic collections; absent facts produce empty collections, not guesses from
payloads. Escalation reason text, assessment findings, task/context payloads, connector targets and
private links remain outside this projection. Persist every fact through the common
result journal; do not add a parallel phase-specific history or infer semantics from
logical Flow/node names. PostgreSQL read indexes must be checked against the retained
record bytes and updated in the same completion transaction.

Diagnostic facts share the complete canonical result document's byte ceiling
(`MAX_FLOW_DATA_BYTES`, 1 MiB). The PostgreSQL JSONB index must match those bytes;
it has no smaller limit on its expanded text representation. This preserves valid
escaped revisions and complete provenance without accepting an unbounded record.
The promotion adapter emits facts only after verifying the exact plan, input,
freshness and observation window. The common owner includes them in its final
completion digest.

Decision facts include an explicit safe explanation: plan and consumed receipt
identities, typed policy reasons, and input/policy digests. They exclude findings,
summaries and rendered prompts. Historical facts omit this optional extension;
restoration preserves their original bytes rather than reconstructing explanations.
