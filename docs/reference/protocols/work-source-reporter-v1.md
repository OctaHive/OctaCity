# Work Source v1, Reporter v1/v2 and review v1 process contracts

`octacity-work-source-protocol` owns independently versioned Source, Reporter and
read-only review contracts.
`octacity-server-work-source` hosts them through the existing verified adapter
registry and process runner. These are optional server-side integrations, separate
from Agent source materialization and the Delivery protocol.

Provider identities are open strings. Native ticket containers, item ids, display
keys and observed states are opaque bounded data. GitHub repository ids, GitLab
project ids and Jira project/item keys do not add variants to Factory execution.
The code Repository selected for Work remains independent of the ticket container.

## Installation and negotiation

An operator installs a regular executable and strict `adapter.toml` in a real
registry directory named for its adapter identity. The common registry checks
permissions, confinement and SHA-256; the host verifies the executable again for
each invocation. Work input cannot select an executable path or install a grant.

The installation envelope is version 1. An illustrative manifest is:

```toml
manifest_version = 1
adapter_id = "tracker"
executable = "provider"
executable_sha256 = "<verified-executable-sha256>"

[protocol.source]
min = 1
max = 1
[protocol.reporter]
min = 1
max = 2

[capabilities.source]
authorize = true
preview = true
cancel = true
credential_class = "work_source_read"
configuration_digest = "<immutable-discovery-profile-sha256>"

[capabilities.reporter]
observe = true
project = true
cancel = true
idempotency = "observe_before_retry"
credential_class = "work_reporter_write"
configuration_digest = "<immutable-reporting-profile-sha256>"
```

Omit both sections for a role to leave it uninstalled. At least one role is
required in a Work adapter entry. A Source range incompatible with the host
does not disable a compatible Reporter range in the same valid installation.
Each operation negotiates against its own range before exposing a protected
handle. The requested version must be advertised exactly; invalid ranges fail closed.
Source remains version 1. The Factory ordered projector requires Reporter version 2
and never downgrades to a bulk version-1 write. Negotiation
uses the verified operator manifest, not a provider-claimed unauthenticated hello.

Reporter publication requires observation and `observe_before_retry`. Source
read, Reporter write, repository read/Job and Delivery authority are distinct.
Handles name private installed grants rather than contain tokens or paths. The
provider must verify the stored grant class, resource/native identity, immutable
configuration and actual network destinations before reading credentials or
performing effects. A class field in a request does not itself grant authority.

Delivery retains its independent install/wire contract and registry. The same
provider binary can implement both protocols, but a Delivery-only manifest or
credential cannot enable a Work role. Manual Factory intake requires neither.

## Wire and operations

Each invocation starts one environment-cleared process for one operation. stdin
and stdout carry bounded JSON followed by a newline; stderr is bounded and is
never returned as provider diagnostics. Every object/enum is closed: unknown
fields, variants, versions and credential classes are rejected.

The Work envelope is `{"family":"source"|"reporter","message":...}`.
Each message has `protocol_version`, `request_id` and `command` or `outcome`.
Commands use `operation`/`payload`; outcomes use `status`/`payload`. Canonical
requests live in the protocol crate's `fixtures/scan-v1.json` and
`fixtures/project-v1.json`.

Source supports `scan`, explicitly advertised `authorize`, and `cancel`. A scan freezes its stable operation id,
installed profile/selector references, exact resource/read handle, network
ceiling, optional fixed update window, opaque cursor and item/byte ceilings.
One successful `page` echoes scan/resource/profile/selector and contains complete
normalized candidates plus an optional next cursor. Duplicate native item ids
within a page or substituted containers are rejected. An empty page is successful
discovery, distinct from a provider failure. A cursor is private provider data;
it cannot authorize an URL, redirect or a broader resource.

Each candidate carries container/item/display/update identities, title, optional
body, explicitly normalized fields, literal labels and native state. Text is
private untrusted input, never credentials, profiles, executable parameters,
admission or Flow authority. Provider DTO decoding and selection happen in the
adapter; translation into the retained application snapshot happens at the server
integration boundary. Comments, attachments and linked-resource fetches are absent.

A group scan supplies up to 63 `additional_selections` beside its primary
selector. The provider evaluates all of them against each same observed item,
returns their union, and includes exact `matching_selections` per candidate.
Missing, duplicate, empty or foreign proofs are rejected before checkpoint or
admission. A legacy single-selector page can omit these additive fields. The
server maps these observations to current members under the group fence; the
provider cannot choose a Factory target. Continuations bind the complete selector
set.

`authorize` carries the original Source operation id, pinned profile, exact
resource/read handle and network ceiling, without a selector, cursor or ticket
text. `authorized` echoes the operation, native container and profile. The host
requires `capabilities.source.authorize = true` before exposing the handle. The
plugin rechecks its current private installed read grant and resource scope; this
is independent of new discovery and grants no management/admission permission.
Cancellation uses the same original Source id. Older discovery-only plugins stay
loadable but cannot supply the current grant check required by the polling worker.

Source v1 optionally supports `preview`, advertised independently with
`capabilities.source.preview = true`. Omission defaults to false; a legacy scan
capability never implicitly authorizes preview. The request uses the exact
`ScanIntent` resource/read handle, selector set, cancellation id and page bounds.
The hosted management reader supplies no production cursor or scan window, takes
one page, and narrows the caller's item/byte limits by every installed profile.
Grant resolution and process execution share one original absolute deadline.

`previewed` echoes scan/profile/native-container identity and contains bounded
native summaries, an optional private continuation and one explanation for every
requested selector on every item. Summaries contain only `item_id`, `display_id`,
UTF-8 title (at most 512 bytes), native state and bounded literal labels. They
contain no body, mapped Artifact input, credentials, internal Issue or execution
instructions. Empty reasons mean a match; closed reasons are `state_mismatch`,
`required_label_missing`, `alternative_label_missing`, `excluded_label_present`
and `predicate_mismatch`. Missing/duplicate/foreign selectors, duplicate native
items, invalid summaries and an oversized encoded response fail closed. A preview
may include filtered items; an exclusive group with several matching members is
ambiguous. Neither result is an admission decision.

The GitHub adapter shares its bounded HTTPS metadata/listing path with Scan,
excludes pull requests, truncates titles on UTF-8 boundaries and issues GETs only.
Provider failures use the existing closed failure response; throttling retains
bounded retry advice and cannot become a successful empty preview. The hosted
reader discards private continuation bytes and exposes only `has_more`.

Both Source v1 and Reporter v1/v2 optionally support read-only `check`. Each role
must advertise `check = true` in its own capability section; omission defaults to
false and never enables a legacy adapter implicitly. A canonical request is
`fixtures/check-v1.json`. It carries `check_id`, the pinned provider configuration,
expected approved `endpoint`, exact resource/private role handle and trusted
network ceiling. It has no selector, cursor, native item, mapping, Factory input
or internal Issue identity. Reporter checks still require `work_reporter_write`;
they cannot borrow Source, VCS or Delivery credentials. The endpoint is an expected
installed target, not an arbitrary fetch URL.

`checked` echoes check/profile/native-container identity and reports separate
`configuration`, `authentication`, `resource_access` and `capability` states, plus
an optional retry hint. States are `ready`, `missing`, `invalid`, `denied`,
`conflict`, `unsupported`, `unverified`, `throttled` and `unavailable`. A Ready
aspect requires its preceding aspect to be Ready. No raw provider diagnostics,
token, handle or task snapshot is returned. An authenticated read does not prove
write readiness: adapters report Unverified when read-only evidence is insufficient
and never create a test Issue, label, branch or review. Checks grant no authority,
activate no polling/admission and advance no production cursor. Cancellation
addresses `check_id` using the role's existing cancellation target field.

Reporter version 1 supports `observe`, `project` and `cancel`. Observe/project repeat the
original projection id, exact container/item/display context, separate write
handle, profile, installed mapping, arbitrary status and network ceiling. Native
labels/workflow transitions stay in the pinned mapping. `observed` reports whether
current state matches it; `applied` requires a matching receipt. Responses echo
the exact operation, native item, profile, mapping and value. They cannot select
another item, rewrite a Factory result or turn partial effects into success.

Reporter version 2 supports `inspect`, `apply` and `cancel`. It rejects version-1
observe/project commands; version 1 rejects inspect/apply. Inspect carries the
same frozen intent and returns `planned`: an exact receipt, opaque SHA-256 field
identities and private conditional steps. Apply carries `{intent, step}`, checks
the current managed values, performs at most one native mutation and returns a
fresh `progressed` plan. A plan grants no write authority. Each step's fields
must include every affected managed group; identities must overlap across mapping
versions and relevant input bindings/installations for the same native item.
Fields must also namespace the canonical provider instance, container and item
to distinguish coincident native ids at unrelated providers. Native semantics
stay in the adapter. Each step must apply a commuting subset of the original
desired effects, including when it arrives late. Temporary transitions or workflow
routes that cannot meet this condition require a different future contract.

Plans allow up to 512 unique fields and 256 steps; each step has 1–256 unique
fields contained in the plan and an at-most-8192-byte token. Combined tokens are
at most 262144 bytes. Matching receipts have no remaining steps. Tokens are
redacted from Debug and are private process data, never telemetry or stored
Factory evidence. The existing total request/response ceilings still apply.

Both roles return `acknowledged` only for their matching cancellation target.
Failures carry only a closed class and optional bounded retry hint; they contain
no raw provider response, URL or free-form diagnostic. The owner retains original
deadlines, retry budgets, outbox ordering and admission/checkpoint authority.

## Bounds, privacy and lifecycle

Requests are at most 64 KiB and responses at most 4 MiB, excluding the framing
newline. Check responses have an independent 8192-byte ceiling, enforced by the
process reader and decoder. A scan may narrow the complete received response ceiling, including JSON
whitespace. Each page contains at most 100 candidates; each encoded candidate is
at most 1 MiB. Titles are at most 4096 UTF-8 bytes; bodies/normalized field values
at most 262144 bytes; fields at most 32; labels at most 64 with 256 bytes each.
Opaque continuations are at most 4096 bytes. Identifiers/handles are at most 1024
bytes; display/update ids at most 256; native states at most 128. Retry hints are
at most one hour. Caller policies can narrow ceilings; provider data cannot raise
them. Inputs are rejected rather than silently truncated.

Credential handles, locators, private candidates and cursors have redacted Debug
representations. Normalized snapshots remain private data subject to the Factory
preparation/Artifact retention policy, not telemetry or Work evidence by default.

The common host enforces an absolute operation timeout, cancellation grace,
framing/correlation checks and whole-tree cleanup, including inherited pipes.
Cooperative cancellation, when advertised, addresses only the original scan or
projection and contains no credential handle. When it is unavailable the host
still force-stops the process tree. Late terminal output cannot replace the
original cancellation/timeout outcome. Failures remain local to the input/effect.

The GitHub executable recognizes these families independently of Delivery and
acknowledges matching cancellation. Its private `github-work.toml` enables Source
and Reporter repositories separately and pins the exact native container/API
profile. It resolves independent read/write grant files only after profile,
resource and network validation; profile drift, unsafe files and grant substitution
return closed failures without provider calls. See the provider's
[installation format](../../../server/infrastructure/octacity-github/README.md#independent-issue-scopes).
Source scans resolve a private pinned selector and return one normalized Issue
page with an opaque continuation, using the same pinned HTTPS SDK transport as
Delivery. Native repository identity, local selector checks, pull-request
exclusion, byte ceilings and strict pagination confinement precede candidate
publication. Reporter observe/project resolve a separate private version-1 mapping
under an exact identity/digest and apply only its explicit managed-label and
optional Issue-state effects. Missing repository labels require repair; unrelated
labels are preserved and final effects must be observed before `applied`.
Source worker composition is an explicit
trusted runtime extension.
Protocol support alone neither advertises an active Issue capability nor starts
polling or provider writes.

The application polling owner retains an original normalized page under the
existing scan fence before processing it. Its inclusive overlapping incremental
window and periodic full reconciliation have distinct stable pass identities;
provider continuations are never transferred between those contexts. Item, page
and canonical normalized-byte budgets bound each invocation independently of the
wire ceilings above. Unfinished private pages have a fixed retention deadline;
cleanup discards their cursor and forces a conservative rescan, with ordinary
Factory admission replay suppressing duplicate Work. The optional runtime Source
worker composes verified reads/current grant checks, exact current group selection,
retained preparation and ordinary admission under this fence. See the
[composition boundary](../../architecture/factory-extension-boundaries.md#optional-source-worker-composition).
Reporter outbox composition is an explicit trusted runtime installation through
`HostedFactoryWorkStatusProjector` / `FactoryRuntimeResources::work_reporter_dispatcher`.
It resolves the original settled Work source, checks the current accepted-action
outbox claim and full permission ceiling, then inspects/applies using the original
operation id and pinned provider/mapping identity under one bounded window.
Provider retry hints narrow the existing outbox policy without renewing its deadline.
A missing or invalid Apply response leaves effects uncertain; an invalid Inspect
response cannot authorize a write. Valid typed Conflict, Permanent,
InvalidRequest and Unsupported failures release the current write permit;
transient, cancelled, missing or invalid completion remains uncertain.
Expired owners cannot settle a replacement
claim. A restarted worker rechecks actual effects without replaying accepted actions.

The memory/PostgreSQL stores assign a per-native-item acceptance sequence atomically
with the accepted action/outbox publication, independent of clocks and worker
arrival. The technical bucket uses Project and opaque native container/item ids
across installations; admission keeps its original installation scope.
Provider instance isolation belongs to the opaque field identities.
Opaque field heads and write hazards are technical correlation state,
not a second Work/Flow authority. Unknown newer scopes block older writes;
known disjoint scopes remain independent. Before every Apply the host revalidates
accepted authority, the current outbox fence and field ownership. Per-field
revisions fence the read window, including a write that begins and finishes
between its two checks. Delivery requires a stable matching read with no
unresolved older overlapping write. A late old write is corrected by the latest
intent within its original time, output and retry bounds. Deadline expiry cannot
cancel an already accepted remote request: unknown older completion remains an
explicit conflict after its original window, never a falsely quiet observation.
Known late completion may release only its original permit, without new write
authority. No provider CAS or permanent protection from subsequent human edits
is claimed. Conflict/exhaustion leaves accepted Work/Run/Flow unchanged.

Native mapping semantics remain entirely inside each provider adapter; manual
admission requires none of them. Stage-local actions use the same original
projection contract before intermediate/nested pipeline completion; stage/action
provenance stays in accepted Factory records rather than entering provider wire
payloads or granting native routing authority. Integration administration and
management/Console authoring retain their subsequent tasks.

Management composition and privacy semantics are documented in
[Factory source preview and diagnostics](../factory-source-diagnostics.md).

## Optional input-owned effects under Reporter v2

An installed Reporter can explicitly advertise `custom_effects = true` alongside
an ordered v2 protocol range. It remains false when absent. This advertises wire
support only; native configuration, Project grants and each accepted action still
authorize the operation independently. The verified host rejects custom effects
before process dispatch when support is absent. Bulk v1 cannot carry custom effects.

`ProjectionIntent.effects` is optional and contains closed bounded `add`, `remove`
and nullable opaque `state` fields. Each add/remove list has at most 64 unique
literal labels, each literal/state has at most 256 UTF-8 bytes, and the lists must
not overlap. The field is absent for existing installed-only requests. A receipt
must echo the exact custom effects; omission or substitution cannot confirm them.
Ordered step tokens bind the entire intent, including these effects, so retry and
late-write reconciliation retain their original scope and finite deadline.

GitHub's private installed status mapping must explicitly set `editable: true`
and may declare `editable_states: ["open", "closed"]` or a subset. With no declared
states, custom mappings preserve native state. Existing `managed_label_groups`
remain the label ceiling. The provider reuses its shared checked effect validator for
case-insensitive native label identity, contradictory effects and bounds. It
rejects unmanaged labels, forbidden states and absent editing support before any
native request. These fields remain installation-owned; pipeline clients submit
neither private configuration JSON nor mapping paths. Factory freezes the typed
logical mapping in its original input version and dispatches only accepted action
effects through the same Reporter/outbox. No extra poller, write path or card command
producer is introduced.


## Independently installed review reader v1

The optional `review` family shares the verified Work adapter host and JSONL
server, not Source, Reporter or Delivery authority. Old manifests remain valid
without it. To opt in, install these additional manifest sections (the digest is
that of the private provider configuration, not a token):

```toml
[protocol.review]
min = 1
max = 1

[capabilities.review]
checks = true
cancel = true
credential_class = "vcs_read"
configuration_digest = "<sha256-of-installed-provider-configuration>"
```

`observe`, `authorize`, optional `checks`, and same-read `cancel` are the closed
operations. Merge, publication, projection, transition and execution commands do
not exist. `authorize` checks private installed repository authority without
provider calls; it returns no metadata. Version/profile/class/capability checks
precede process dispatch. The existing `vcs_read` credential class is separately
required; ticket read/update and Delivery classes cannot substitute it.

The bounded intent pins a server-owned `read_id`, provider configuration digest,
installed resource alias, native code repository, native repository-scoped review
key, independent credential handle and permitted network hosts. Check pages also
pin the original head, opaque continuation and caller-narrowed item/byte bounds.
The wire accepts provider-neutral identities; GitHub uses a positive canonical PR
number scoped to the verified native repository and a forty-hex-character commit
SHA for checks. Display strings, ticket keys, branches and returned URLs never
select an endpoint. Response subjects must echo the original read/profile/native
repository/review; check heads must also match exactly.

Frames retain the common 64 KiB request and 4 MiB response ceilings. Each check
page is capped at 100 records and the caller's lower item/encoded byte limits.
Missing facts and unknown provider states/conclusions remain unknown. A partial
page, an empty list or a provider `success` conclusion cannot establish Factory
acceptance, merge permission or an Issue transition. Check pages contain bounded
IDs, names, visible producer, normalized lifecycle/conclusion and safe navigation;
provider outputs, annotations, bodies and logs are excluded.

The concrete GitHub reader extends the existing private `github-work.toml` with
`capabilities.review_repositories = ["installed-code-alias"]`. The existing
`repositories` table pins that alias to owner/name/native repository ID. Source
and Reporter aliases remain independently configured. The same existing private
credential directory and `GithubCredentialManager` repository-read class are used;
there is no ambient-token fallback or new token form. Existing private file and
network confinement checks apply.

GitHub verifies the current repository ID, then reads one exact PR or one commit
check-runs page through the shared bounded HTTPS transport. PR base-repository and
number correspondence and check head correspondence are checked. Pagination
reuses Source's logical cursor and Link validation. Its context includes original
read/profile/repository/review/head and bounds; Link values are validated and
never fetched as network authority. Each invocation makes one bounded attempt;
rate-limit advice remains a closed failure with a bounded retry hint. The caller
owns any subsequent explicit retry or continuation, under its original budget.
The shared process host bounds deadlines, cooperative cancellation and process
tree cleanup. GitHub review-approval aggregation and legacy commit-status
aggregation are not implemented; review/check summary fields remain absent rather
than inferring a complete result from one check page.

`HostedIssueCodeReviewObservations` implements the existing application observation
port. Its explicit profiles reuse `ManagedIntegrationAccess` with
`IntegrationPurpose::RepositoryRead`, exact installation/configuration/native
repository/executable pins and the accepted management security partition. Current
managed grants are checked before and after the provider read under one original
deadline. Observation time is captured before dispatch. Metadata visibility is
local and separate from protected reads, so revocation can block refresh while
retaining already visible history. Optional local Repository and exact frozen
publication-policy mappings prove lineage correspondence without provider calls;
missing mappings keep that provenance unavailable. No mapping grants forge writes.

`ReadIssueCodeReviewChecks` exposes one original-head page to installed consumers.
Explicit review attach/refresh can retain that bounded page as normalized external
CI in the existing atomic review observation journal; it is not Factory evidence
and does not synthesize acceptance or required-check policy. The [Issue review HTTP
contracts](../issues.md#review-attachment-and-retained-http-observations) compose the
existing retained observation port. [Console review cards](../issues.md#console-review-cards-and-explicit-attachment)
use those retained reads and explicit commands. The [typed Checks inspection](../issues.md#subject-bound-checks-and-artifacts-http-inspection)
reads retained original-head facts without provider dispatch; its
[Console pane](../issues.md#console-checks-and-artifacts) uses the same bounded
observations and preserves historical heads. Retained-data queries stay passive.
Ordinary reader profiles and manual tasks require no monitor. A deployment can
enable the independent Delivery PR monitor described below.

Qualification covers the native GitHub adapter against a controlled HTTPS peer
and its real JSONL process, plus a fake MR vocabulary through the same protocol,
process host and managed-grant reader. It is not live GitHub qualification and
makes no native GitLab/Jira support claim. See the
[6.11 verification record](../../../openspec/changes/archive/2026-10-22-add-factory-work-card/verification-6.11.md).
The provider endpoints follow GitHub's
[PR read](https://docs.github.com/en/rest/pulls/pulls#get-a-pull-request) and
[commit check-runs read](https://docs.github.com/en/rest/checks/runs#list-check-runs-for-a-git-reference)
contracts.

## Head-scoped review reader v2

An installation that supports head-scoped feedback advertises `max = 2` in
`[protocol.review]`. It can keep `min = 1` for existing metadata and check reads.
Before dispatch the host verifies the executable, advertised version and
profile. The GitHub adapter resolves and checks the installed `vcs_read` grant
inside the process before any provider I/O. Use a credential scoped to the
repository with read permissions for **Metadata**, **Pull requests** and
**Checks**. Current Issue inspection uses version 1.

Version 2 `reviews` and `checks` require an exact commit SHA. The GitHub adapter
verifies that the PR is open and both sides belong to the installed repository.
It checks the PR identity and head before and after each page. A changed head,
closed PR or mismatched repository yields `conflict`. Continuations are tied to
the operation, read, repository, PR, head and page bounds. The adapter issues
requests through the installed API path. It accepts equivalent GitHub
repository-ID paths and case differences in the owner and repository names of
links and review records. The API origin, prefix and operation path must still
match. When a `last` link establishes the final page, the v2 cursor carries
that bound across subsequent requests. A missing `next` before the bound or
a contradictory `last` yields `protocol_fault`. Version 1 keeps its existing
cursor format and pagination rules.

`reviews` returns submitted change requests, approvals and dismissals for the
exact head. Each record carries the stable review ID, account ID, submission
time in Unix microseconds and currently observed repository permission. The
adapter verifies the account's identity against the repository permission
endpoint. Plain comments, pending reviews, known bot accounts and historical
commits carry no review decision in the response. A review or inline comment
with an explicit `user: null` is skipped. A missing `user` field or malformed
author identity in an otherwise eligible record yields `protocol_fault`.
For each authorized change request the reader requests up to 100 inline
comments in one page, even when the summary is empty or the outer review page
contains a single review. It keeps findings from the submitting reviewer on
the original PR, review and commit.
Findings carry a repository-relative path, optional line and diff side, and
reference text. Thread replies and diff hunks stay outside the result. Each
summary or finding body is limited to 4096 UTF-8 bytes. The reader examines at
most 100 inline comments across one response page, including comments that
are filtered out. A continuation or a response that exceeds this budget
yields `protocol_fault`.
[GitHub pull request reviews](https://docs.github.com/en/rest/pulls/reviews#list-reviews-for-a-pull-request)
[GitHub inline review comments](https://docs.github.com/en/rest/pulls/reviews#list-comments-for-a-pull-request-review)
[GitHub repository permissions](https://docs.github.com/en/rest/collaborators/collaborators#get-repository-permissions-for-a-user)

`checks` requests all attempts for the exact SHA. A record carries the GitHub App
ID, check suite ID and start and completion times in Unix microseconds when
available. The App slug is display metadata. Missing or tied times can leave
attempt order unknown. When GitHub reports completion before the start, the
adapter omits both times for that attempt. Its conclusion, including
`skipped`, and the other results on the page remain available. GitHub caps
this endpoint at the latest 1000 check suites.
The adapter samples the first suite with a page size of one and returns
`unsupported` when the suite count exceeds the cap. The suite count must agree
with the presence of a next page and any advertised last page. The number of
distinct suite IDs seen in the check page and suite sample together cannot
exceed the reported count. A nonzero check count with zero suites or other
contradictory suite evidence yields `protocol_fault`. `coverage` carries the
one-based page number and provider `total_count`. The protocol verifies their consistency with the page
size and continuation. A completed check without a verified producer remains an
observation. The response excludes raw check output, logs and annotations.
[GitHub check runs](https://docs.github.com/en/rest/checks/runs#list-check-runs-for-a-git-reference)
[GitHub check suites](https://docs.github.com/en/rest/checks/suites#list-check-suites-for-a-git-reference)

Consumers must finish the bounded paging pass and reconcile counts and
duplicate IDs across pages before applying any policy. The read protocol
supplies scoped evidence. The caller owns reviewer and producer eligibility,
retry reconciliation and any decision to start rework.

### Server reconciliation of required checks

The Server uses the v2 `workflow_checks` and `workflow_jobs` operations for
the exact installed repository, open PR, and head. The adapter manifest
explicitly enables these operations with `workflow_checks = true` in
`[capabilities.review]` and advertises v2 in `[protocol.review]`. The host
rejects unsupported operations before starting the adapter process. Existing
v1 and v2 `checks` installations can omit the new capability.

The Server validates the complete check pass before requesting job evidence.
It reads the jobs of each distinct suite once per pass, even when that suite
spans several check pages. Job continuations are scoped to one suite. The
GitHub adapter verifies the suite's workflow run, repository, head repository
and SHA on each job page. It verifies the job scope and the original API
origin of its check link without following the link. The server requires the
exact check ID and identical names from the Checks and Jobs APIs before
attributing a result to a workflow job. The operation requires repository
Actions read permission in addition to the existing repository read access.
Provider failures retain their classification and retry hint.
[GitHub workflow runs](https://docs.github.com/en/rest/actions/workflow-runs#list-workflow-runs-for-a-repository)
[GitHub workflow jobs](https://docs.github.com/en/rest/actions/workflow-jobs#list-jobs-for-a-workflow-run)

The check and job reads share one deadline. The caller also sets a check
page limit. The Server verifies each page's scope, position, item count and
continuation before proceeding. Repeated check IDs in Checks and repeated
cursors within a page sequence invalidate the pass. Across all suites and Jobs
pages, each native job ID must be unique, including jobs without a check link.
Each linked check ID must also be unique in Jobs, including links to checks
absent from the Checks read. One Checks record can still match one Jobs record
for the same check ID. The Server rejects the page containing a duplicate before
following its continuation. The verified workflow run must agree across the job
pages for its suite. Exhausting the check page limit with a valid continuation
yields a distinct diagnostic.

The application policy selects the latest confirmed run for the configured
workflow, event and PR. Confirmed runs contribute to that choice even when
their jobs have no matching check. The policy requires the configured check
producer for a verdict. If the required job is absent in the latest run,
the outcome is missing.

In that run, the highest provider attempt number wins for the required job.
A partial retry preserves results for jobs it did not rerun. When Jobs already
reports the latest attempt and the matching check is absent from the Checks
read, the result stays indeterminate. When GitHub omits `run_attempt`, the
`workflow_jobs` response keeps the verified check ID and name and omits the
optional `attempt` field. If a matching job in the latest confirmed run has no
attempt number, its order is unknown and the result is indeterminate, even if
the check is absent from the Checks read. An earlier unpaired attempt with a
known number does not displace a verified later one.
Checks from other PRs and known identity mismatches are ignored. A potentially
matching check with unverified job identity or PR association leaves the
outcome indeterminate. Multiple matching checks at the same latest attempt
are also indeterminate.

A completed `failure` establishes a test defect only when the configured
check reserves that conclusion for test defects. A check that uses
`failure` for both test and infrastructure failures uses the unclassified
policy. The infrastructure policy and timeouts provide a separate
diagnostic. Pending, cancelled, skipped and indeterminate results, as well as
a verified passing retry, supply no test-defect signal. Assessments retain
the exact head and selected native attempt identity. Existing Issue
inspection continues to use v1, and the original v2 `checks` operation
retains its existing response shape and permissions.

### Polling a confirmed Delivery publication

To enable polling, add `review_polling` to the private integration catalog and
`continuation` to the matching `review_readers` entry. The installed read-only
adapter must support v2 with `workflow_checks = true`. The monitor uses v2
for metadata, reviews and checks. Existing Issue inspection still uses v1.

| `review_polling` field | Accepted values |
| --- | --- |
| `poll_milliseconds` | Positive polling interval up to `maximum_backoff_milliseconds` |
| `maximum_backoff_milliseconds` | Configured backoff ceiling from `poll_milliseconds` through 3,600,000. A longer validated provider `Retry-After` takes precedence. |
| `batch_size` | 1–32 |
| `check_pages` | 1–200. The page budget applies to review decisions and check reconciliation. |
| `store_timeout_milliseconds` | Optional per-operation PostgreSQL timeout of 1–60,000. Defaults to 5,000, independently of integration and VCS timeouts. |

`batch_size` bounds each polling batch and, separately, concurrent rework
preparations. Polling continues while a rework slot is occupied. A ready
observation without a free slot is retained for reassessment at a later poll.
The initial lease covers the integration read and its database work.
During rework preparation, the Server renews the fenced lease once per store
timeout for up to four store timeouts at a time. A Server failure leaves that
short recovery window regardless of the total VCS budget. Losing the lease
stops preparation. The Server renews the lease before committing Work.

During rework admission, each authorization check and storage call gets
its own store timeout. This includes the admission context, each distinct
verification input, Repository lookups and the installed execution catalog.
Each used VCS reference resolves under the VCS timeout and cancellation grace.
The PR head and pinned SHAs use their known revisions directly. The final
provider read gets its own full integration timeout and cancellation grace.
A timeout in that read uses the provider backoff.

`continuation` selects these immutable inputs:

| Field | Value |
| --- | --- |
| `configuration` | Published Configuration reference with `id`, `version`, `project_id` and `definition_digest` |
| `flow` | Exact published root Flow reference with `id`, `version` and `digest` |
| `repository` | Local code Repository UUID mapped to this installed reader |
| `publication_target` | Admission's frozen publication policy reference with `identity`, `version` and `digest` |
| `required_checks` | Optional list of up to 100 unique `{ "identity": { "name", "producer_id", "workflow_id", "event" }, "failure": "test_defect" }` records. Other failure meanings are `infrastructure` and `unclassified`. |
| `rework` | Optional `{ "max_rounds": 3, "reviewer_ids": [12345] }` object. `max_rounds` accepts 1–65,535 and counts accepted rounds per PR. `reviewer_ids` defaults to an empty list and accepts nonzero numeric user IDs. With `rework`, the combined number of distinct reviewer IDs and required checks is limited to 64. |

The worker recovers registration from the exact successful publication terminal
of a completed Issue Run. It verifies the original PR, candidate and frozen
publication policy before enrolling the native PR once. If an operator already
attached the same PR, the monitor records the verified Delivery receipt and
lineage alongside the original attachment and keeps its history. A manual
attachment by itself confers no execution authority. Discovery remembers
completed Runs rejected by the immutable publication check under that policy.
Temporary read failures remain eligible for rediscovery. Registration runs in
its own bounded batches at the configured polling interval. Each registration
storage call gets a fresh PostgreSQL timeout. Authorization uses the integration
read timeout. Waiting for registration does not delay polling enrolled PRs.

The durable monitor pins the original receipt, head branch, scoped Issue
association, policy and read grant. Reordering required checks or the
reader's `network_hosts` leaves the canonical policy fingerprint unchanged.
An existing monitor with an older ordered fingerprint is upgraded under its
lease when the catalog still matches that fingerprint. Keep the ordering
used by the previous deployment through the first successful claim after
upgrade. A change to check policy or to the set of permitted hosts changes
the pin.

The worker claims only due monitors with expiring, fenced leases. A restart can
resume expired claims and continued polling respects the existing due time.
Transient failures preserve the last accepted observation and pending rework.
An open response must contain a usable head both on the initial poll and on
the final provider read. A missing head uses the same backoff as other
incomplete responses. A confirmed merge or closure can omit the head.
Both reads honor a longer validated Retry-After. Revoked grants and removed policy selections block
further provider reads under the original pin. A confirmed merge or closure retires the monitor. Approved
open PRs remain eligible for periodic observations while awaiting manual merge.
Polling updates the retained Issue observation journal. If the check list
would exceed the journal's 32 KiB limit, the record keeps the prefix that fits
and sets `has_more`. Rework policy still evaluates the complete check read.
The monitor saves authorized rework observations in the same transaction that
sets or clears pending signals. The initial result survives a failed
preflight. Rechecked feedback for an open PR stays in the journal even if
Work admission fails or the Server restarts before settling the poll. A
manual refresh and a poll that record the same observation reuse the journal
entry. New IDs use the full normalized observation in a separate digest
namespace. Replays
recognize older entries identified by their retained check prefix.
A registered PR waiting for feedback, available execution capacity or manual
merge consumes no additional Run slot, Build, Agent or model tokens.

### Durable admission of a Delivery rework intent

The admission operation accepts an exact open, non-draft PR observation with
native IDs for eligible human reviews or required check attempts. It binds
the observation to its monitor lease and freezes the head, branch, original
publication, accepted Issue revision and policy fingerprint. The new Work
uses the observed head as its repository revision and retains the original
repository definition version, task and acceptance artifacts. A capture step
that uses the Work revision as its rework parent must check out that exact
Repository version and observed PR head. Its admitted-base source uses the
observed SHA. An explicit SHA on the capture step or its admitted-base source
must match the head. Independent source aliases keep their configured revision
selection, including aliases for the same Repository. Both pending
and accepted intents use a 64 KiB JSON storage ceiling. The Flow must consume
the exact `delivery-pr-rework` input schema.

PostgreSQL claims the native events and publishes the intent, Work, Run and
Issue association in one ordinary admission transaction. Each native event
can authorize one accepted intent per PR. A second intent waits while a
rework Run is active. Fresh admission requires an observation from the
current lease and policy. A retry of the original accepted intent returns the
same Work and Run after a lost response, lease expiry or a policy fingerprint
upgrade. Receipt lookup uses the original intent digest and scoped monitor
identity.

The optional `continuation.rework` policy sets `max_rounds` and the
`reviewer_ids` allowlist of native numeric account IDs. Only the latest
unambiguous change request of an allowed reviewer with current write or
admin access can supply a review trigger. A required check supplies a
trigger when its latest verified attempt is classified as a test defect.
Both reasons enter one frozen input when observed together. The retained
check list also shows required checks whose attempt or outcome is unknown.
Their display keys come from the configured check identity.

A full later poll records the latest unconsumed signals for its head even
when a rework Run owns the slot. Before committing Work, the worker reads
the PR and re-evaluates reviews and required checks under the same policy.
If the feedback could trigger rework, the worker reads PR metadata again
under the same integration deadline. The PR must still be open on the same
head and out of Draft. Work uses the frozen intent only while the current
unconsumed signals still produce that same intent. A successful check retry,
a withdrawn change request or a new signal can replace the pending intent
for reassessment on a later poll. The final metadata records its own read time.
If the head stays open and unchanged, the observation includes checks with
their original read time. The Issue's External CI view uses that time for
check results and the metadata time for entries without checks.
If the head moves or the PR closes or merges, the
monitor writes the previously collected feedback and fresh metadata as two
journal entries and clears pending signals in the same transaction. When
both records share a timestamp and the final record is replayed, the Issue
still projects that final state. History keeps the original timestamps and
record order. An open PR with a new head remains due for a later poll.
Renewal, policy rekey, reconciliation, settlement and fresh Work admission
check the original lease against the PostgreSQL clock after staging their
changes, just before commit. Waiting on a database lock cannot extend a
claim's authority. On expiry the transaction rolls back the renewal or any
changes to policy, observations, pending rework or new Work. The worker
renews the lease before admitting Work. Previously accepted receipts remain
replayable.
The allowance counts accepted rounds across all heads, including cancelled
rounds. Exhaustion retains the pending reasons and keeps polling for PR
closure or merge.

When admission refuses the current intent because of the launch policy, an
incompatible Coder checkout or an unavailable admission configuration, the
monitor retains that cause alongside the pending feedback. It rechecks
eligibility on a later poll. A superseding observation clears the refusal.
Transient failures remain retryable and do not become policy refusals.

A continuation with no `rework` policy only observes the PR. Automatic
admission also requires the ordinary automatic launch policy and the
published rework input binding.

Before the original Delivery Run, publish a Flow and Configuration from
`ticket-delivery:v14` for repository-neutral Delivery or `ticket-delivery:v15`
for OctaCity's declared repository checks. These presets can append a verified
commit to the existing PR. Keep automatic admission enabled and set
`continuation.rework` explicitly. The monitor uses the original publication's
pinned Configuration. Presets v12 and v13 still finish at `pr_rework_verified`.
v11 still ends at `pr_rework_pending_execution`. Previously published Flows
and Runs keep their contracts. The stand's default presets stay the same.

The entry sends ordinary Issue snapshots through the existing Delivery
route. It recognizes follow-up Work by the exact immutable input schema
and checks the observed head against the admitted Work revision. Coder
receives that revision and up to 12 bounded notes. The selection alternates
authorized reviews and confirmed required-check failures before adding extra
notes from an event. Events outside the selected batch remain eligible for a
later round under the same policy. An authorized change request without usable
text receives a safe fallback note and counts toward the same limit. The v1
input retains its original trigger set and admission identity. Review text
participates in admission only for the v2 execution input. Long comments are
shortened at a UTF-8 boundary after checking the whole comment for credential markers. Inline
findings include the repository path and line when available. External notes
are prompt data. Native event IDs still deduplicate admission, and the final
preflight must produce the same frozen findings for a fresh admission.

The new Work keeps the original Issue revision, task and acceptance
artifacts, and publication receipt. Its accepted Issue summary uses the
same field types and presence rules as the configured Delivery Flow.
It takes the protected inventory and coverage from the successful verifier
selected by the original publication's recorded mappings. This includes
verification selected through a gate or recorded under a configured output
name. Coder and Reviewer receive no protected files or inventory.
The verifier rechecks the historical record, exact installed verifier,
inventory and every protected file's bytes and retention before accepting
the new candidate's verification. The v2 Context must select the exact pinned
inventory, and historical recovery filters producers by that reference even
when other inventories appear in the Context. It checks files one at a time
against the pinned sizes and digests. File contents stay out of public diagnostics and
model context. An absent historical handoff ends the Run at
`pr_rework_inputs_unavailable`. A mismatched Work head ends it at
`pr_rework_head_mismatch`. The Run also distinguishes missing or expired
protected inputs from a verification proof or verifier that differs from
the pinned values. The verifier checks the artifacts' actual retention again
after input recovery, including when evidence collection reopens the inputs
past the minimum retention promised by the original plan.
After Build acceptance, these causes are retained as result rejections
alongside the Build and its available usage, even if the Build failed or
usage is unknown. A successor can observe that exact Build after the node
dispatch deadline while its Run claim is current. Polls of an active Build
read its ordinary state without reloading verifier inputs. If a failed Build's
input proof cannot be restored, its stop still retains the Build and its
available usage. Confirmed loss of the input proof appears as
`validation_inputs_unavailable`, with the existing more specific rework
rejections used when known. A known rejection remains in the stop receipt even
when terminal accounting is unavailable. Final result qualification checks
actual input retention and signed facts against the same observation time,
after reading the retained Attempt. That observation also checks input retention
when the command reader has already stopped on report expiry. Input loss takes
precedence in both paths and preserves the stop's available usage. Expired
protected inputs in a rework Run produce `pr_rework_verification_unavailable`.
When the inputs are still retained, an expired result from a successful Build
produces `validation_evidence_expired`
with the available accounting. This includes reports whose verified publication
metadata survives deletion of the bytes. A store that cannot list this verified
history reports it as unavailable. A published-only list is insufficient to
establish which reports existed or how many output bytes they used.
The deadline still limits new dispatches and evidence freshness. Before a Build exists, a missing or
corrupt inventory object pinned by a v2 rework input stops context preparation
with the selected input name, even when its publication record remains.
Transient storage failures remain retryable. Job compilation reuses the
candidate verified under its dispatch claim. Terminal observation shares one
verified materialization between signed Job comparison and verifier report
validation. Later terminal observations check retention again.

For an early v2 schema without the capture manifest field, admission and
recovery compare material in that exact frozen shape. A schema that declares
the capture reference checks a Flow's selection against the exact artifact
identity, digest and size frozen from the original publication at admission.
A conflicting selection fails in context preparation before reading the
selected artifact. The original inventory, acceptance and verifier identities remain part of
both comparisons.

Before admitting executable rework, the Server resolves the Coder by its
versioned implementation input contract in the pinned Flow. Renaming a
route outcome or inserting a routing gate preserves the checkout rule.
An explicit checkout must use the pinned Repository and exact PR head. A
moving source used by Coder is frozen at that head, and an implicit checkout
uses the Work's exact subject. PR rework keeps that parent through internal
corrections. The Agent
restores the previous candidate tree while capturing the result on the
admitted PR head, even when the ordinary recapture toggle is off.
Independent source aliases retain their own selection rules.

The existing Coder checks, independent Reviewer and required verifier gates
qualify each new candidate. Coder receives the original PR notes alongside
the latest Delivery findings. Agents must advertise
`change_set_capture_on_work_base` for this recapture mode. For public deliverables,
the Agent rechecks the previous publication's file paths in the new candidate
tree. A source-only correction can keep an earlier required document, test, or
script. Surviving inherited files and cumulative Work changes have separate
bounded indices. A removed file supplies neither coverage nor a row in the
inherited deliverable index. If the selected manifest is missing, expired
or invalid, the Run names that input in its preparation failure. Temporary
storage failures continue through the existing retry path. This uses
`change_set_retained_deliverables`. Previously published Flows retain their
original capture behavior. A successful rework
reaches `pr_rework_verified` on Delivery presets v12 and v13. Preset v14
adds conditional publication for repository-neutral Delivery, and v15 adds
it for the OctaCity check plan. They require a trusted publisher supporting
ordinary publication on v1 and conditional append on v2 or later. A manifest
without v1 is rejected by the Delivery registry. The original v1 publication
remains available to ordinary Issue Runs. Earlier Flow versions and their Runs retain their
published contracts.

When a write acknowledgment names the PR, a host with an installed Delivery v4
adapter can use `confirm_publication`. This read-only command carries the original
`DeliveryIntent` and the retained `review_identity`. Its observed receipt has the
same shape as a v1 receipt and must carry the same PR identity as the command.
The provider checks the repository, refs and verified revisions without depending
on the editable PR description. A 404 for the retained number leaves the read
pending within the original attempt deadline, even if the live ref has changed.
A closed, unmerged PR remains a conflict after deletion of its head ref. For a
merged PR, the exact recorded head can satisfy the receipt after that ref is
deleted or recreated at another revision. A pinned v1–v3 adapter, or recovery
without the PR identity, continues to use the original v1 observation and
publication marker.

The host requests a separate acknowledgment only when the installed Delivery
manifest declares `write_acknowledgment = true`. For initial publication,
Factory reserves shutdown and settlement time plus its configured poll interval
inside the original attempt deadline.
The current lease still bounds settlement. Existing manifests that omit the
declaration keep their previous operation budget and can return a complete
receipt in the publish response. The host can still retain a valid correlated
acknowledgment if an adapter sends one on its own.

Recovery details are negotiated independently of a separate write acknowledgment.
GitHub can confirm a transient failure or timeout before it attempts a PR write
while using the complete-receipt path. Factory may then release its write
reservation and retry. A failure during read-back after attempting a POST or
PATCH keeps the write state uncertain and allows only observation.

The new rework path carries the original publication receipt and native
repository into the trusted publication step. It appends one verified child
commit only to the original branch after checking the open PR, its pinned
target and the current write grant. The Git lease enforces the exact expected
head at mutation time. Before contacting the provider, Delivery saves the
verified PR identity for the exact update and pinned publication target.
Recovery can then confirm the same verified commit even if retention hides
the original Run before Delivery accepts the push receipt. An older in-flight
update can save this identity while its original publication is still
available. A provider throttle on a branch read or write defers the next
provider call until the saved retry time. The retained branch receipt and
external review state are available at `pull_request_updated`.
The checkpoint belongs to the rework Run. Saving it checks that Run's
visibility under the same lock used by retention, so a delayed worker
cannot recreate a checkpoint after cleanup.

The update's verified checks go into a managed PR comment. The description,
title and other comments retain human edits. When confirmation is pending,
the branch receipt and an outbox operation with the same stable update ID
are committed together. The Run can finish and release its slot. Subsequent
polls update the outbox state independently of the immutable Run receipt.
Delivery protocol v3 reads the original comment separately from the branch
update. This read can confirm the comment after the branch advances or the PR
closes. It uses the accepted rework record when the original Run is no longer
visible. Starting a new comment requires an open PR at the verified SHA,
a complete lookup, a current grant, and unexpired review, verification and
attempt deadlines. The adapter checks both the PR metadata and the Git ref
again after reading the comment pages.

Before sending the comment, the worker permanently reserves the one POST for
that update under its active outbox lease. After a lost response or worker
restart, it only reads for the original marker. GitHub does not provide an
idempotency key for this POST. If the worker stops after reserving and before
sending, the operation can therefore expire with the summary unconfirmed.
Each claimed item starts with its own observation time. The read-only recovery
window ends one original attempt budget after the attempt deadline. The worker
can determine that cutoff from the accepted attempt even when the full Run
snapshot is temporarily unavailable. A retry time at or beyond the cutoff
exhausts the operation. Exhausting the budget for one dispatch allows another
read while the recovery window is open. The same rule applies if the adapter
returns a summary receipt after the dispatch runs out of time. If one attempt
lookup is temporarily unavailable, the worker can still settle the other
items in the batch.
PostgreSQL checks the active lease again under the subject lock before
recording a new settlement. A Run hidden by retention cannot be claimed for
another delivery or authorize a comment reservation. If retention removes
an operation or another owner takes it over before settlement, the summary,
status Reporter and automatic Issue field workers continue with the remaining
claims. Dispatch counters reflect only settlements accepted by the store.
A claim at the maximum stored attempt number is settled as exhausted if it
needs another retry. The same rule applies during takeover and offline restore.
Exact replay of a recorded terminal settlement returns the retained result.

The PostgreSQL worker queue indexes the due time of the current state of each
operation. The append-only journal remains the source of replay and diagnostics.
Migration 0151 initializes the current states from the journal, and subsequent
appends update the current state in the same transaction. A bulk append
projects only its last state per operation. Terminal states stay
out of the due indexes and prevent older observations from reopening completed
effects. Pending effects and expired leases retain their original ordering.
The worker checks visibility by looking up the Run ID of each due operation.

The bounded Run snapshot counts operations through a Run-scoped index on the
current-state table. It reads the latest journal record by its ID and the
original pending record by its operation and attempt, when present. Diagnostics
use the same pointer to the latest state. Delivery diagnostics page by operation
ID within the Run. PostgreSQL uses the cursor as an index range even when it
reuses a generic prepared plan. For the first page, the range begins before all
32-byte IDs, including the all-zero ID. Reporter and Source share the journal
order when selecting the current record from a snapshot. Intermediate retries
stay in the journal. An exhausted or rejected operation leaves the
verified branch receipt intact. See the
[Delivery v2 branch update contract](../../../server/infrastructure/octacity-github/README.md#conditional-review-branch-update).

In the Flow editor, a fallback record can be disabled by an exact incoming
schema and an optional field path within that incoming payload. An empty
path disables the record for the whole matching schema. Keep its projection
in the branch where the record is available.

A mapping can test the fallback record's own presence. Required and alternate
inputs on a single step must be compatible with the one incoming channel.
The editor checks capture conditions against the server's UTF-8 byte limit
for JSON pointers. In the candidate revision settings, enable Work-base capture
and enter the field path. An enabled empty path selects the input root and
uses the Work revision whenever a candidate is selected. Disabling the option
clears the condition. Existing Flows with an absent or `null` condition keep
their original capture parent.
