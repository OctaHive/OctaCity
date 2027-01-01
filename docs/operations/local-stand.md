# Local Apple Silicon stand operations

This runbook operates the local development and integration stand on an Apple
Silicon Mac. One launcher owns the hybrid lifecycle: PostgreSQL, MinIO, the
OctaCity server, and the UI gateway run as Linux ARM64 containers in OrbStack,
while one OctaCity Agent and its Microsandbox provider run natively on macOS.

This stand is not a production deployment and does not provide release
qualification, operator authentication, remote access, high availability,
backups, or availability guarantees. The management API is unauthenticated and
is safe here only because nginx publishes it on the loopback interface. Do not
expose port `8443` through a LAN address, tunnel, or public proxy.

## Prerequisites

Use an Apple Silicon Mac. Intel macOS, Linux, Windows, Docker Desktop, and
Colima are outside this stand's supported host contract. The current topology
requires:

- OrbStack running its Docker-compatible Linux ARM64 engine, with Docker
  Compose available through the `docker` CLI;
- Xcode Command Line Tools, Git, Python 3, OpenSSL, `protoc`, and `curl`;
- the repository's Rust toolchain, currently Rust 1.99.0 through
  `rust-toolchain.toml`;
- outbound HTTPS access to the pinned container registries, GitHub release and
  source archives, crates.io, and the npm registry during the first build; and
- enough free disk space for Rust and UI builds, container images, PostgreSQL,
  MinIO, the native installation, Agent workspaces, and Microsandbox state.

OrbStack includes its Docker engine and Compose tooling. Follow the official
[OrbStack quick start](https://docs.orbstack.dev/quick-start) if it is not
installed. Nested KVM is unavailable on Apple Silicon, so Microsandbox must
remain native; do not try to move the Agent into OrbStack or substitute an
unisolated provider. See OrbStack's
[nested virtualization note](https://docs.orbstack.dev/machines/#nested-virtualization).

Run these checks from the repository root:

```shell
test "$(uname -m)" = arm64
xcode-select -p
docker version --format '{{.Client.Version}} {{.Server.Version}} {{.Server.Os}}/{{.Server.Arch}}'
docker compose version
rustc --version
cargo --version
protoc --version
python3 --version
openssl version
git --version
```

The Docker server result must end in `linux/arm64`. Start the OrbStack app if
the Docker API is unavailable. The launcher stages and verifies the pinned
Microsandbox 0.7.15 binary and firmware itself; a separate global `msb`
installation is neither required nor used.

## State and source revision

The default private state root is:

```text
~/Library/Application Support/OctaCity/local-stand
```

All commands below use that default. To use another location, choose an
absolute path outside the repository and export it before the first command:

```shell
export OCTACITY_LOCAL_STAND_ROOT="/absolute/private/path/octacity-local-stand"
```

The launcher rejects symbolic, repository-owned, home-directory, root, and
otherwise broad state paths. It creates accepted state directories with mode
`0700` and private files with mode `0600`.

Microsandbox runtime state uses a deterministic owner-only directory named
`/private/tmp/ocm-<uid>-<stand-hash>`. The short path is required by the macOS
Unix-socket limit; `reset` reports and removes it together with the configured
state root and named volumes. Ordinary `down` preserves it for the next `up`.

The launcher captures the committed Git `HEAD` once for native staging and image
preparation. Compose startup and bootstrap use the same revision as Server,
gateway, and MinIO. The launcher retains those Compose files and the gateway's
bind-mounted configuration under `compose-inputs/<revision>` in the stand root
so container restarts can still read them. The Delivery guest and the Codex
installer use that revision's runtime policy. The archive layout and companion
release policy also come from the same commit. If `HEAD` changes during startup,
the next invocation picks up the new commit. Commit the revision that is meant
to run before starting the stand. The first `up` builds and downloads pinned
artifacts. Later starts reuse verified images, archives, and native
installations when their identities still match.

The launcher records the Compose source and the ordered list of files in
`compose-inputs/active-revision`. `status` and `logs` use that selection
even if the checkout or installed overlay configuration changes. Cleanup can
read the record without creating or changing it.
Startup and recovery run `docker compose config --quiet` with those files
before writing the record. A full `up` records the new selection after
bootstrap and Agent startup succeed. The preliminary bootstrap stack records
its selection after its Compose commands succeed. A failed startup leaves the
previous selection intact. Before staging a new revision, the launcher copies
the previous active selection and the file lists observed on existing
containers into the cleanup history. For a stopped legacy stand without a
selection or container labels, `up` uses the same saved-snapshot fallback as
`status` and archives the recovered selection. The history retains these
selections when startup replaces the active record or removes old containers.
If the previous metadata or YAML is unusable, startup reports a warning. The
installed Agent's manifest can identify a snapshot directory. Confirmation of
its file list requires a saved selection or an explicit container file list.
When a receipt is unusable, `up` retains its original contents in cleanup
history before publishing a new active revision. An empty `active-revision`
is retained as an empty history record, so startup can continue while
destructive cleanup remains blocked by the unresolved record.
Cleanup requires every file in each saved list, including older
`.superseded` records. A shorter selection from another record or a container
label cannot substitute for a missing overlay. `reset` reports the missing
file and preserves the volumes and host state. After the overlay is restored,
`reset` uses the full list to check which volumes are external. With damaged
or superseded history, `status` and `logs` can use inferred inputs for
inspection without publishing them, and `up` and `down` preserve only
confirmed previous file lists. `up` records the files it uses for its new
startup attempt. A Factory update checks the previous Compose
files before stopping the project. If those files are
unusable, it validates the new files and uses them to stop the project
while preserving its volumes. A Docker shutdown error still stops the update.
Newly prepared snapshots require a successful startup record. A later
`status` cannot select one from its directory or from leftover container
labels after a failed startup.

Before invoking Compose for startup, the launcher saves each distinct
validated selection in `compose-inputs/start-attempts/`. A repeat with the
same source and ordered files reuses the saved record. The previous
`last-start-attempt` format remains readable. Cleanup also reads labels from
remaining ordinary services, including stopped containers from older attempts.
It saves their distinct file lists before removing the containers, even when
the history already has newer entries. If an exact container label names a
missing overlay, its full file list is retained as an unresolved attempt.
Compose may reuse a service whose older label lists only the base YAML.
`up` retains both lists and keeps the full attempt unresolved. `reset` reports
the missing overlay and preserves volumes and host state until that history
is usable.

`down` and `reset` use the saved attempts and the active selection
independently. They continue stopping services with the usable files if another
selection fails and report the failures. `down` preserves volumes and the
attempt records. After stopping Agent, a confirmed `reset` captures the
effective Compose configurations with `--all-resources`. This includes unused
volume declarations and declarations used only by disabled profiles. A volume
declared `external: true` in any of those configurations is preserved under
its actual Docker name, including volumes with historical Compose ownership
labels. Shutdown uses the same captured configurations for volume removal.
The initial capture resolves variables from `.env` and merges `label_file`
entries into service labels. `down` uses the resolved values and labels and
keeps the services selected by `COMPOSE_PROFILES` at capture time. It drops
`depends_on` entries marked `required: false` only when the target service
is absent from the captured configuration. If Compose cannot provide a
complete configuration, `reset` preserves volumes and host state so cleanup
can be retried. If Agent shutdown fails, the launcher still attempts to stop
Compose services and preserves the volumes and host state.

After Compose cleanup succeeds, `reset` also removes the remaining managed
volumes identified by this project's Compose labels. This covers declarations
renamed or removed from legacy YAML. The preview excludes external volumes,
and the additional cleanup leaves volumes of other projects and volumes
without Compose ownership labels untouched. `reset` deletes the host state
only after volume cleanup succeeds. Neither command changes `active-revision`.

For a stand without this file list, the launcher reads working-directory and
Compose file labels from the stand's Postgres, MinIO, MinIO initializer, Server,
and gateway services. It ignores one-off containers, other service names, and
snapshots under another stand root. Running services take precedence over
stopped services. Compose can keep the earlier file labels on services it
reuses after an overlay is added. The launcher selects an observed list that
contains every shorter list in its original order. It reports a conflict when
the preferred labels point to different directories or no single observed
list can account for the others.

For a legacy checkout, `down` preserves the known working directory and ordered
files in `compose-inputs/legacy-selection` without creating an active revision.
`status` and `logs` can read that selection after the containers and their
labels disappear. Cleanup history remains separate from this selection. Keep the
original checkout available until the stand is upgraded or reset. Recovery
accepts the base Compose file and the Factory and integrations overlays.

A record containing only a revision still selects that saved snapshot. If
there is no record and no eligible label, the launcher looks for the snapshot
matching the installed Agent revision or the sole legacy snapshot with a
Compose file. This fallback excludes snapshots that require a startup record.
A missing or unreadable Agent configuration does not prevent this
recovery. When the original file list is unavailable, the launcher uses the
installed Factory and integrations configuration to select the overlays,
validates the result, and records the list.

## Start, inspect, and stop

Start or converge the complete stand:

```shell
tools/local-stand up
```

The command returns only after Compose health checks pass, bootstrap converges,
the native `msb doctor` preflight succeeds, and the expected Agent registers as
online. Repeating `up` is supported and must not create another Pool or Agent.

Before starting containers, both the launcher and Factory bootstrap prepare
images from the same Compose files used for startup. This phase allows up to
15 minutes for registry downloads. It reuses the pinned PostgreSQL image when
it is already present and skips images supplied by the local build. Container
startup then runs with pulls disabled, so the `--compose-wait-seconds` budget
is available for service readiness. A `Compose image preparation failed` error
identifies a failure before container startup. After a successful download,
rerun the same stand command to reuse the image.

Inspect the combined container and native state:

```shell
tools/local-stand status
```

A usable stand reports `state` and `agent` as `running`,
`agent_registered` as `true`, and all long-running Compose services in both
the `running` and `healthy` arrays. `partial` means the stand is not usable;
inspect logs before retrying.

Show a bounded tail from Compose, the native Agent, and Microsandbox preflight:

```shell
tools/local-stand logs --tail 200
```

The permitted tail is between 1 and 10,000 lines. Logs are designed not to
contain credentials or presigned URLs, but still review them before sharing
because repository commands can emit project-specific content.

On startup failure, the launcher collects the last 200 Compose log lines before
removing containers and atomically saves at most 1 MiB in
`logs/compose-startup.log` under the private stand root (mode `0600`). The failure
output names this file. `tools/local-stand logs` also shows it under **Last failed
Compose startup**, including after the failed containers have been removed.
Collection has a ten-second timeout; collection failure does not replace the
original startup error or prevent cleanup.

The gateway records normalized paths without query strings. Nginx diagnostics
for the cache and object-transfer hosts are restricted to process-critical
events because lower-level proxy diagnostics can embed complete presigned URLs.
Management and Agent hosts retain the normal diagnostic level.

The console virtual host imports the same routing, caching, MIME, CSP, framing,
and referrer-policy snippets as the supported production fixture. See the
[operator console deployment runbook](operator-console.md) for the shared
same-origin contract. The local certificate and loopback-only exposure remain
development conveniences, not a production topology.

Stop the exact native Agent process group and the Compose project while
preserving PostgreSQL, MinIO, enrollment, Agent, cache, and Microsandbox state:

```shell
tools/local-stand down
```

`down` is idempotent. A later `up` reuses the durable state and is the normal
restart procedure.

The private supervisor stops its own Agent process group. If graceful stop
fails, it sends SIGKILL even if the control client disconnects while receiving
the response. After an acknowledged shutdown, the launcher waits for the owner
and its live descendants to exit before removing the ownership record.

## URLs and local CA

The gateway uses one fixed loopback TLS port:

| Surface | URL | Purpose |
| --- | --- | --- |
| Console and management | `https://octacity.localhost:8443/` | UI and same-origin management API |
| Liveness | `https://octacity.localhost:8443/health/live` | Server process is live |
| Readiness | `https://octacity.localhost:8443/health/ready` | Required stores and workers are usable |
| Agent protocol | `https://agent.localhost:8443/` | Native Agent only |
| Remote cache | `https://cache.localhost:8443/` | Authorized runners only |
| Object transfer | `https://objects.localhost:8443/` | Presigned artifact transfers only |

PostgreSQL, MinIO, and raw server listeners have no host-published ports. The
protocol origins are not operator web pages.

Use the generated public CA without modifying Keychain trust:

```shell
CA_CERT="${OCTACITY_LOCAL_STAND_ROOT:-$HOME/Library/Application Support/OctaCity/local-stand}/pki/local-ca.pem"
curl --fail --silent --show-error --cacert "$CA_CERT" \
  https://octacity.localhost:8443/health/live
curl --fail --silent --show-error --cacert "$CA_CERT" \
  https://octacity.localhost:8443/health/ready
curl --fail --silent --show-error --cacert "$CA_CERT" \
  --output /dev/null https://octacity.localhost:8443/
```

Browser trust is optional. To trust only this generated public CA in the
current user's login Keychain, run:

```shell
security add-trusted-cert -r trustRoot -p ssl \
  -k "$HOME/Library/Keychains/login.keychain-db" "$CA_CERT"
```

Never import `local-ca-key.pem` or `gateway-key.pem`. Remove trust before a
destructive reset, while the public CA still exists:

```shell
CA_SHA256="$(openssl x509 -in "$CA_CERT" -noout -fingerprint -sha256 | cut -d= -f2 | tr -d ':')"
security delete-certificate -t -Z "$CA_SHA256" \
  "$HOME/Library/Keychains/login.keychain-db"
unset CA_SHA256
```

Keychain commands may prompt for the current user's approval. Restart an open
browser if it does not notice a trust change immediately.

## Factory triage installation

The default `tools/factory-stand` command installs the actual two-stage triage
pipeline with an explicit private GitHub token file and native ChatGPT login.
It leaves intake disabled and creates no demonstration Work or Run. Follow the
[default triage setup, Console and recovery procedure](#default-two-stage-triage).
The private root and `OCTACITY_LOCAL_STAND_ROOT` match `tools/local-stand`;
`--root` overrides them. All roots still share one Compose project and port 8443;
choosing a different root does not create a second independent running stack.
Do not operate two installations concurrently.

### Select an operator-owned Factory installation

To start with a complete operator-reviewed Factory catalog, use the existing ordinary installer through `factory-stand`:

```shell
tools/factory-stand \
  --factory-profiles /absolute/private/factory-profiles.json \
  --factory-runtime-bundle /absolute/private/runtime \
  --factory-agent-profile /absolute/private/agent-policy.toml
```

The catalog and Agent policy use the same private file contracts as
`tools/local-stand up`. The optional Runtime bundle supplies explicitly installed
programs. Agent executable identities and independent policy are validated by the
ordinary configurator/preflight; selecting a catalog does not grant worker access.
Before the first explicit installation starts Compose, bootstrap or the Agent,
the packaged server also validates the installed catalog offline, using the same
validator as installation updates. A rejected catalog prevents service activation.
The same `--root` and `OCTACITY_LOCAL_STAND_ROOT` selection applies to this path.

This path installs the selected catalog without merging generated triage profiles,
downloading its Codex runtime or seeding Runs. A GitHub
Source connection is installed only when explicitly selected with
`--github-repository`; an MCP endpoint does not require an unrelated Source
connection. Runtime-bundle and Agent-policy flags require `--factory-profiles`.
Default triage `--source-repository` and `--source-revision` flags cannot be combined
with the explicit catalog; the catalog and ordinary Build definitions own its
execution inputs.

Omitting these installation flags selects the default disabled triage installation.
Ordinary startup still refuses to replace a different installation implicitly.

To update an existing initialized stand, explicitly review and supply its complete
catalog and independent Agent policy, then add `--update-factory-installation`:

```shell
tools/factory-stand \
  --factory-profiles /absolute/private/factory-profiles.json \
  --factory-runtime-bundle /absolute/private/runtime \
  --factory-agent-profile /absolute/private/agent-policy.toml \
  --update-factory-installation
```

`tools/local-stand up` accepts the same update flag. Both catalog and Agent policy
are required. The existing installation must be recognizable by the ordinary
configurators; edited generated files are rejected. The installer stages private
server and Agent files under the shared lifecycle lock, validates the native
Agent and the packaged server offline, and only then stops the stand. Activation
atomically exchanges the generated configuration directory. Startup failure
restores the previous configuration after stopping candidate services; it leaves
the stand stopped so the operator can retry its previous explicit setup.

If the packaged validator rejects a Factory catalog, the launcher displays its
typed safe reason when available: the technical category for a duplicate alias,
or the native executor collection count and limit, or the JSON line/column for a
schema error. For example, `codex: 257 entries exceeds limit 256` identifies the
native compiler collection to inspect. Keep retained bindings needed by old Runs;
loading historical references no longer consumes a configuration draft's capacity.

The offline `validate` command emits a `factory_installation_failure` JSON frame
for these failures. The launcher accepts only known codes, closed technical
categories and bounded integer fields from that frame. It does not relay private
catalog values, decoder messages, paths, instructions, tokens or raw process
output. Unknown/older validator output falls back to the validator exit status.
Preflight removes its temporary secret copies and leaves the installed generation
unchanged; it creates no Work, Run or Build.

The update also recognizes the previous generated Factory Agent configuration
that omitted `require_cached_images`. It verifies the exact old rendering
without accepting other edits, leaves it in place during preflight, and enables
the current cached-image policy only when the candidate configuration is
activated atomically. Startup failure restores the original configuration.
Ordinary configuration generation still rejects drift; this compatibility check
is restricted to verification of the previous installation during an update.

Updates preserve PostgreSQL/object volumes, registration credentials, Agent work
and cache, integration authority and installation receipts. Optional installed
Runtime/Delivery/Signal bundles are retained when omitted from an update. A retained
GitHub integration keeps the executable pinned by its installed manifest even
when the new Server image ships another version. Startup verifies the retained
executable digest; it does not overwrite that version or accept modified bytes.
Repeating
identical inputs does not stop the stand for replacement. For an ordinary later
`up`, repeat the installed catalog, Agent policy and optional bundle selections;
`down` followed by `up` needs no reset. Installation updates do not publish profile
versions, repin models/transports, change reviewed Runtime settings or replay
Work. Existing qualification and revocation rules still govern retained profiles.
The [packaged MCP qualification](../../openspec/changes/archive/2026-10-28-enable-local-stand-runtime-mcp/packaged-mcp-verification.md)
records the tested macOS ARM64 → Microsandbox 0.7.6 → Linux ARM64 Codex 0.161.0
composition with Octa 0.8.0. It covers authenticated HTTP/stdio, peer-enforced
read/resource restrictions, revocation, cancellation and retained native records
after restart. Its finite peers do not certify a particular GitHub/GitLab/Jira
MCP server; qualify each real server's authentication and read-only resource
authority independently. Once the Build and all its Jobs are confirmed stopped,
missing trustworthy terminal usage stops the Run with incomplete, unknown
consumption and releases its execution slot. It never turns missing measurements
into zero usage or a successful business result. Active executions still need
their ordinary stop/compensation confirmation.

In Console, open **AI settings → Runtime** under the intended Project. Runtime
settings prepare shared MCP choices and permission limits. **Choose model and
reasoning** opens that Project's existing AI-agent/profile editor; choose an
agent and edit or create its profile there. An open profile draft survives the
round trip, and new bindings still require explicit selection and publication.

For authenticated MCP, choose an **Installed MCP connection** rather than entering
a token. Runtime and profile controls show its logical credential reference and
read-only resource scope separately from model login and server Reporter writes.
An unmatched authentication binding requires installation qualification. Expand
**Installation prerequisites** for catalog/Agent setup, network/executable limits
and the required native-client authentication/enforcement/capture checks. Saving
confirms configuration only; it does not test connectivity or start execution.
See the [Console qualification](../../openspec/changes/archive/2026-10-28-enable-local-stand-runtime-mcp/runtime-profile-guidance-verification.md)
for the tested English/Russian narrow-keyboard path.

### GitHub connections in the personal Factory stand

The default `tools/factory-stand` installs the selected public task repository
and enrolls its GitHub connection using the explicit private token file. Defaults
are declared in `deployment/local-stand/factory-triage.json`; the code repository
is selected separately. Initial selection of a different resource is explicit:

```shell
tools/factory-stand --github-repository OWNER/REPO \
  --github-token-file /absolute/private/github-token
```

Existing unrelated stands are not converted implicitly. Compatible starts reuse
the retained resource and connection without widening grants or undoing revocation.
When the catalog also includes PR monitoring for the same repository,
`tools/factory-stand` selects the retained GitHub Issues installation by its
installation identity. Both integrations remain available after restart.

During default Factory startup, `--github-token-file` also authenticates the
GitHub API lookup that verifies the pinned Microsandbox release asset. The
explicit token takes precedence over `GITHUB_TOKEN`; native staging without the
flag retains the environment fallback. This does not use the separate
`--delivery-token-file` publication credential. The release token is passed only
to the metadata request, never to build arguments, build environments or generated
installation files. Release/tag identity and archive checksum checks still apply.

A fully verified native input set is reused without another release lookup.
Its cache identity includes the OctaCity commit, so rebuilding another commit
can require a fresh lookup even when the upstream release has not changed.
When GitHub explicitly reports an exhausted API quota (`403`/`429` with
`X-RateLimit-Remaining: 0`), startup stops immediately with the affected release
and recovery advice. Without authentication, supply the explicit token file
(or `GITHUB_TOKEN` for standalone native staging). If the authenticated quota is
also exhausted, retry after GitHub resets it. Other transient failures retain
bounded retries; an identity mismatch still fails closed.

For task import/status synchronization without triage resources or a model
runtime, use the ordinary stand entry point with an explicit public task resource:

```shell
tools/local-stand up --github-repository OWNER/REPO
```

Both commands use the same `factory_integrations.configure_integrations` seam.
Its trusted defaults live in `deployment/local-stand/source-policy.json`:
bounded Issue reads, an unrestricted native selector with editable narrowing,
optional Factory task/acceptance preparation, and separately scoped Reporter
effects/delivery bounds. The ordinary Source acceptance rule reads `## Acceptance` from
the native body; missing acceptance blocks Factory admission, not task import.
Default triage instead selects its Project-bound versioned process-completion
document and preserves missing ticket-authored acceptance.
The current `triage-completion/v3` preset covers the analyst filling selected
Issue fields and distinguishes accepted analysis from the guarded save receipt;
it does not establish implementation acceptance. The Source installation test
pins its version, digest and criteria when checking the frozen preparation mapping:
`python3 -m unittest discover -s tools/tests -p test_factory_source_installation.py`.
Default native effects support explicit open/closed state changes. On a fresh
public-repository installation, the launcher also reads the existing GitHub label
catalogue and installs those names as selectable additions/removals. The snapshot
is limited to 128 labels, 256 UTF-8 bytes per name and a 64 KiB native mapping;
an unavailable, invalid or oversized catalogue stops installation instead of
silently installing incomplete choices. Each label has an independent conflict
scope. Installing these choices performs no write and creates no GitHub label;
configured updates preserve unrelated labels.

The label snapshot is part of the immutable installation identity. Repeated
starts reuse it offline rather than discover new labels or widen pending effects.
An existing state-only installation retains its empty label scope; its UI explains
that no label updates are available. A different label snapshot requires an
explicit new trusted installation and review of connection/source settings. Do not
edit a retained bundle in place or reset its database to refresh these choices.

The private generated catalog references `source-profiles.json`; selector/mapping
files are named by their logical identity hash and pinned by content SHA-256.
The normal server entrypoint installs them with owner-only permissions alongside
the verified adapter and retained credentials. Repeated starts validate the same
immutable files. Existing Runtime/Profile settings and Factory receipts are not
rewritten. Repeating `up --github-repository OWNER/REPO` reuses the original native
repository ID without a GitHub lookup, so provider outage does not block startup
of a compatible retained installation. Local adapter bytes and the complete
immutable bundle are still validated; another repository, changed pins or an
incomplete bundle are rejected without replacement or network fallback.

The [packaged Source runtime gate](../testing/source-runtime.md) qualifies actual
Console/nginx/Server import, reviewed status delivery and separately enabled
Factory admission against a native adapter and hermetic HTTPS provider. It records
package pins, controlled restart barriers and public canonical identities. It
performs no live repository write and qualifies no model or Agent backend. Older
metadata-only pre-release test bundles require explicit trusted regeneration;
retain old connection pins/history and review new metadata/grants. Future
consolidated enrollment remains in `simplify-integration-setup`.
Ordinary body-acceptance profiles contain no Project, code Repository or Factory
target IDs. Triage process criteria explicitly bind the reviewed Project;
current connection grants and published input controls still resolve execution
authority independently. Enrollment reuses the existing protected management APIs.

This is a pre-release test stand. Earlier metadata-only integration bundles are
not silently rewritten into another native configuration: their pins differ.
Use an explicitly selected fresh disposable root to test the new installation;
keep any existing stand/data until deliberately choosing to remove it. No released
installation migration is introduced here.

The launcher builds **committed** sources. Commit a local fix before rebuilding;
editing the working tree alone does not update its images. The server image now
includes the independent `octacity-github` executable. Initial setup resolves the
public repository's native ID without authentication and installs its exact
resource ceiling. It never reads GitHub CLI sessions, local credential stores or
`GITHUB_TOKEN` to configure the connection. Private-repository identity bootstrap
is not provided by this setup.

For the ordinary resource-only setup, open **Integrations**, create a named GitHub connection and select the installed
repository/purposes. Enter your token in the separate credential form. Reading
tasks and updating them retain independent handles; remote token permissions do
not grant an OctaCity Project access. Publish Project grants separately, then
explicitly activate the connection if intended. No polling/input or task-card
creation starts merely by installing or creating a connection.

The optional overlay keeps the existing server bundle and installation receipts
unchanged. Its separate private `config/integrations` bundle is immutable and
reused on subsequent starts. A mismatched installation is rejected rather than
overwritten. `tools/local-stand status`, `logs`, `down` and `reset` detect the same
overlay. The `integration-state` volume retains private material across server
restarts; a deliberate reset removes it with the rest of the disposable stand.
If the volume is recreated, startup reads the GitHub provider SHA-256 from the
retained integration manifest. It uses the packaged executable if its digest
matches, or the exact executable from the installed Delivery archive when
available. Startup verifies the copied bytes before publishing the executable
to the volume. If neither source matches, it reports the required digest without
installing any binary. If an earlier failed startup left the binary from the
current image in the volume, startup replaces it atomically with the verified
archived binary.
Other mismatched files and symbolic links still stop startup.
Restoring the executable does not recover credentials from the lost volume or
the Project and Pipeline records held in PostgreSQL.

The integration overlay also attaches only the server to a separate non-internal
`integration-egress` network for outbound provider requests. PostgreSQL and MinIO
remain on the internal stand network; no server or storage host ports are
published. Installed adapter host/resource ceilings still apply. Without this
outbound route, a saved token can coexist with an access check reporting ready
configuration, unverified authentication and unavailable resource access. Token
replacement does not repair missing container connectivity.

The integration overlay adds `FOWNER` to the root startup stage so it can reapply
private directory modes after a restart, when retained volumes already belong
to the runtime UID. Startup still drops to the unprivileged server user; the
base stand's capability set is unchanged.

This personal mode delegates local administration to the gateway service, not to
an authenticated human account. HTTPS remains bound to `127.0.0.1`. The gateway
uses a dedicated Unix socket shared only with the server, mounted read-only in
the gateway; the server verifies kernel peer UID `101` and applies the configured
service principal. Another UID, ordinary TCP, browser headers and forwarded
protocol claims cannot establish this identity. It is not authentication for a
shared deployment. Token bytes are private server files (`0700` directories,
`0600` files) and are never returned by the management API.

Read-only connection checks use the installed adapter. Generated Source/Reporter
profiles make their bounded choices available; Project import, Factory input and
task synchronization still require separate explicit review and activation.
Installation and read checks do not qualify live writes.

`/health/factory` reports the independent Source/Factory scope: `disabled` when
optional capability is absent, `unavailable` (HTTP503) for incomplete protected
API composition or a consumer without a recent successful pass, and `ready`
after all installed checks pass. It includes Project import, input/catalog/history,
task synchronization and the Issue, Factory Source and Reporter consumers.
Startup and readiness do not contact a provider. Provider failures remain in the
affected task/input/delivery diagnostics; `/health/ready` and manual task/CI
operation do not depend on them. A healthy scope proves composition and worker
health, not successful import, execution or status delivery; qualify those journeys
separately.

## Verify readiness and a real job

### Optional Factory installation

Use [Factory operations](factory.md) for the mode/readiness distinction and the
operator journey. A demonstration or healthy stand does not replace the exact
source revision's release, real-backend and provider/model qualification gates.

#### Default two-stage triage

`tools/factory-stand` installs an explicit example using the ordinary Factory
APIs: a Project agent assesses eligibility and a separate systems analyst
classifies eligible work. Reusable agents come from
`deployment/local-stand/factory-agents.json`; connection scope is explicit seed
data and does not depend on an agent alias. The example release, initial Project
fields, completion document and common local writer come from
`deployment/local-stand/factory-triage.json`. Step assignments live in the release's
`assignments-v4.json`. These defaults are not prerequisites for **Add pipeline**.
Triage setup and Delivery validation capacity read these checkout defaults through
one UTF-8 loader. The installer reads guest image build inputs and
`deployment/local-stand/retained-image-layout.json` from the selected Git snapshot.
The launcher seeds only an unpublished Project field catalog, calls the shared
read-only preset resolver, then publishes its ordinary editable Flow and disabled
Configuration through the same owners as Console. It does not reconstruct result
schemas or map output paths. One Project-derived form defines both the result and
selected Issue write set. The local save grant belongs to the Flow, not Agent tools.
Published operator catalogs and exact retained installations survive restart.
Server retains their states, accepted results and exact selected Context.
The launcher retains installation references only. Intake and Configuration
start disabled; installation does not invoke a model or create a demonstration
Build, Work or Run.

On an initialized Apple Silicon host, create the stand's own ChatGPT session
with the installed native Codex CLI. Put the GitHub PAT in an owner-only regular
file outside the repository, then use an empty disposable stand root:

```shell
chmod 0600 /absolute/private/github-token
tools/factory-stand-login --root /absolute/private/triage-stand \
  --codex /absolute/path/to/codex
tools/factory-stand --root /absolute/private/triage-stand \
  --github-token-file /absolute/private/github-token
```

Without `--codex`, the login command searches for `codex` in `PATH`. If it is
not found there, select an existing executable explicitly as shown above; the
CLI may be installed inside ChatGPT.app without being on `PATH`. For a path
containing spaces, quote it: `tools/factory-stand-login --root
/absolute/private/triage-stand --codex "/absolute/path with spaces/to/codex"`.
An explicit path must point to a regular executable file. If it does not exist,
correct the path; if it is not executable, check its execute permissions or
select another installed CLI, then retry the same login command.

The token is never a command-line value or repository setting. Enrollment uses
the ordinary Integrations credential/check/activation and Project-access APIs
for the installed GitHub resource and its supported purposes. This grants no
additional GitHub permissions beyond the PAT. Override `--github-repository
owner/repository` and `--source-repository https://github.com/owner/repository`
explicitly for a different ticket/code repository; `--source-revision` pins a
code revision independently of completion criteria.

Both stage profiles select `gpt-6.1-sol`. `factory-stand-login` starts native login
in an empty private home and publishes the resulting session under
`secrets/factory-model-login`. It retains the selected native CLI path for future
checks. Use the same `--root` as `factory-stand`; omit it for the default root.
The personal `CODEX_HOME`, credentials, configuration and history are not copied.
Existing installations with a copied login need this separate sign-in once.

Startup refreshes the stand session and checks authenticated account/model access
before building or starting services. If an active Job owns the session lock,
startup reports that the session is in use and continues through the normal
owned update/shutdown path. It does not refresh or replace that active session.
Each new model Job still performs the required bounded check
before materializing its credentials or starting the task. Native Codex owns token
refresh; refreshed credentials are persisted under the same private-file lock used
by running Jobs. A normal stand update adds the check to retained Agent credential
references without changing pipeline bindings or operator grants.

Run `tools/factory-stand-login --check --root /absolute/private/triage-stand` to
check access without an interactive login or a model turn. Revocation or provider
failure produces a bounded failure with a safe explanation; a revoked session
requires another `factory-stand-login`. No API-key fallback or custom OAuth client
is installed. The check does not reserve future provider quota or guarantee that
a later request cannot fail.

Session contention returns exit `75` (`EX_TEMPFAIL`), independently of access
denial (exit `2`). The check reads native credentials only after acquiring the
session lock, so an owner's in-progress file update cannot look like invalid
authentication. The Agent retries a busy check or credential lease once per
second within the Job's original deadline; cancellation interrupts that wait.
After the current owner releases its lease, the next Job reads the refreshed
file and starts its task once. A token rotation between the check and lease
acquisition triggers a fresh read, never publication of the stale snapshot.
An expired deadline ends the Job as timed out, not as failed authorization.
Closing the native client's input pipe also produces a bounded failure: cleanup
still terminates and reaps that client even if closing the pipe raises an error.

The stand's `factory-triage.json` declares a 150,000-token budget per stage
and 300,000 per Flow/Configuration. Cached input tokens remain part of measured
token consumption. These workflow budgets are independent of the pinned binary
installation; changing a limit publishes new profiles and Flow/Configuration
versions, while existing Runs retain their original limits.

The same private Runtime installer also installs the separately checksummed
`codex-code-mode-host` from the selected Codex release. Its pinned archive is
declared in `deployment/local-stand/factory-runtime-companions.json`; repeated
starts verify retained bytes without replacing drift. The generated Agent
inventory and stage permissions select it explicitly, and its declared guest
filename lets Codex locate its tool host beside the CLI. It receives no additional
MCP scope or provider credentials.

The server image includes the ordinary digest-pinned Git VCS adapter and its
HTTPS Git transport. The default stand installs its Repository integration
automatically, so the reviewed default branch is resolved to an exact revision
at Work admission; no manually copied commit SHA is required. This installation
uses anonymous reads for the public code repository, independently of the GitHub
Issue connection and model/MCP credentials. This Repository is Work correlation
for Source admission; the example's two reasoning steps explicitly select no
code and use a source-free ordinary worker. Neither inherits a checkout from the
Work subject. A later code-backed step needs its own compatible worker/profile
and explicit source attachment through the ordinary editor.

Resuming a pre-VCS stand through the same `tools/factory-stand` command upgrades
only the recognized generated configuration through the ordinary atomic update.
Database/object-store contents, published Flows/Configurations, current Agent
credentials, input targets and filters are retained. After that VCS upgrade, an
enabled standalone triage input whose scan exhausted transient/unavailable
attempts is republished unchanged through the normal versioned management API
to resume its retained preparation. Disabled inputs and exclusive groups are
untouched. Unchanged subsequent startup does not replenish attempts again.
Missing VCS resolution support is a configuration failure, rather than a
transient provider error retried eight times.

#### Delivery on the default stand

The normal `tools/factory-stand` command installs the **Coder**, **Tester**,
**Reviewer**, and **DevOps** profiles. Find them under **Factory → AI agents**.
Reuse the same `--root` when updating an existing stand to retain its published
pipelines, tickets, Runs, integrations, and storage volumes.

On upgrade, profile seeding uses the current paginated capability catalog.
Retained aliases that are available only to historical Runs are not queried or
republished as new profiles. Existing operator profiles and the retained runtime
catalog remain unchanged; current replacement capabilities can seed new profiles.
An unavailable historical alias therefore does not interrupt stand startup with
`management query returned HTTP 422`.

Native upgrades can retire a compiler whose source-free Build Configuration changed
after a guest-image rebuild. Delivery setup recovers that exact template from
the retained `evidence/factory-runtime-catalog-*.json` files when the original
`triage/factory-profiles.json` seed no longer matches. The toolchain, complete
Build Configuration reference and evaluator purpose must match the installed Triage runtime;
identical copies across archives count as one template. Conflicting matches or
missing evidence stop the update instead of substituting another compiler.
The recovered compiler is used only as an installation template: normal native
qualification still excludes retired plugins from execution. Keep these private
archives when updating an existing stand; no Flow edit or data reset is needed
for this recovery.

Delivery is the Flow you build in Console to implement a ticket, verify the
candidate, and optionally open a draft pull request. Start with an Issue whose
applied fields and evidence satisfy the consumer, whether prepared manually or
by triage. Coder prepares the change, protected commands compare the
base and candidate with the same checked tests, and Reviewer assesses the
candidate. DevOps prepares the PR text when the Flow includes publication.
Tester writes acceptance checks in a separate AI step with read-only access to
the selected source. Factory keeps the test files and the author's trace private.

Automatic rework of an existing PR is an opt-in Delivery configuration. Choose
the continuation-capable preset explicitly and configure its exact reader and
publisher before the first Delivery Run. Rebuilding the default stand preserves
the earlier Flow and Run contracts.
[Delivery continuation setup](factory.md#enable-continuation-for-new-delivery-runs)

The initial Coder profile reads source code. To prepare a change, install the
writable profile with `tools/factory-stand --delivery-write-directory tools`.
Replace `tools` with a directory in your repository. Repeat the flag for
additional directories and select the same write scope on the Coder step.

For a Tester-authored suite, select **Tester · Delivery (test author v2)** in the
protected authoring step. Connect the admitted task and acceptance criteria,
the accepted requirements, and the source the Tester may read. The step uses
the protected test handoff result from the Delivery example. Select
`delivery-baseline-isolated-v2-tester-assertions-…` for the Build before Coder and
`delivery-candidate-isolated-v2-tester-assertions-…` for the Build after independent review. Bind both
to the inventory from the same Tester step. The baseline must observe a
completed assertion failure before implementation. A passing baseline stops
with no change, and a setup failure stops preparation.

The installer publishes separate pairs of protected commands bound to the same
Tester inventory. Ordinary `delivery-{baseline,candidate}-isolated-v2-tester-assertions-…`
commands run checks without UI preparation. For UI acceptance, explicitly select
`delivery-baseline-isolated-v2-ui-tester-assertions-…` and
`delivery-candidate-isolated-v2-ui-tester-assertions-…` in the corresponding
**Build command** controls. Both checks must use the same environment choice.
The UI commands prepare UI prerequisites automatically; shell/backend checks do
not depend on an unrelated UI lockfile or the existence of a `ui` directory.
The separate `ui-verification` image target installs the frozen pnpm dependencies,
generated API contracts and the Chromium headless shell matching the locked
Playwright version. It also contains the pinned Rust compiler, Cargo's offline
registry and the pinned Octa source dependencies needed to export this project's
API from its selected revision. A C linker is installed at image-build time.
Compiler symbols are stripped while keeping the standard library intact. A fresh
runtime stage receives the read-only tool payload once, so the saved guest archive
fits the existing 2 GiB import bound without duplicated build layers. The pinned
pnpm cache is activated during image construction and remains readable to the
non-root verifier; invoking pnpm does not require a registry connection.
The offline Cargo registry contains compressed crate archives and sparse index
records for the packages in `Cargo.lock` and the approved historical lockfile.
Cargo fetches these exact dependencies at image-build time, including packages
the current exporter does not compile. Collection runs under the Cargo-cache
lock, and later stages copy an immutable snapshot. The snapshot excludes other
package versions and expanded source caches. At verification time Cargo
unpacks needed archives into private temporary source storage, leaving the
installed archive/index cache read-only.
Browser system packages are installed at image-build time
using [Playwright's browser installer](https://playwright.dev/docs/browsers).
The verification target explicitly installs Debian's `ca-certificates` package;
the slim Node base does not guarantee its trust-update utility. The derivative
Delivery guest can therefore add the public stand CA with
`update-ca-certificates` while its build network remains disabled. No package
installation or certificate download is needed in that offline derivative build.
The gateway still contains only static Console assets. The Delivery guest extends
this verified Debian image and adds the public stand CA and pinned sandbox helper;
model credentials and workstation files never enter its build context.

The pinned Node image uses the official
[Debian Trixie variant](https://github.com/nodejs/docker-node/blob/main/README.md#nodetrixie).
It also supplies Delivery's GNU C library: the packaged Octa runner requires
`GLIBC_2.39`, which the previous Bookworm guest could not load. Node's version
is unchanged; the base is fixed by digest in `deployment/local-stand/inputs.json`.
The ABI regression starts that unchanged packaged runner inside the actual built
guest with no network and a read-only release mount. Rebuild the ordinary stand
to install this compatible environment fix; new Runs resolve it normally.

Each UI verifier command prepares one disposable copy of the source. Its checks,
including supplemental checks, share that copy read-only. Preflight and
verification each have their own writable scratch directory. Package and lockfile
fingerprints must match the installed dependencies. A changed API producer or
generator can regenerate `ui/.generated` offline in the disposable copy using
the selected revision's inputs. A dependency mismatch remains
`environment_unavailable / indeterminate`. The retained
baseline report preserves a closed `preparation_failure` code: dependency mismatch,
generated-contract mismatch, missing/damaged toolchain or preparation timeout.
The same field covers failures after preparation: `check_execution_failed`,
`check_timed_out`, `check_output_limit_exceeded`, `check_dependency_unavailable`,
`check_browser_unavailable` and `assertion_result_missing`. Shell stdout/stderr
are privately bounded to 64 KiB per stream (512 KiB for the Octa protocol);
only finite categories cross the process boundary. Module/browser categories
describe reported errors, not a verified diagnosis of the repository. Exit 1
without the required assertion marker remains indeterminate, never a product defect.
Candidate reports preserve it on the affected indeterminate class. The verification
gate copies the typed class results into its failure diagnostic; the Run overview
explains the cause and corrective action in either phase, with a link to its exact
terminal source attempt. A preparation cause cannot be attached to a passed or
failed assertion. Private subprocess text is never copied into a report or summary. Explicitly
imported test packs keep their own declared environment requirements.

A technically `completed` Run can have a failed terminal such as
`test_preparation_blocked`. PostgreSQL-backed detail and list reads retain that
configured outcome, its source step and the closed preparation reason. The
Console displays `blocked` and the reason rather than presenting technical
completion as successful delivery. This also restores the summary of earlier
completed Runs with retained source records; it does not retry them. A baseline
environment failure ends before implementation and PR publication, so that Run
has no delivered pull request. A confirmed failed candidate assertion follows
the configured bounded rework route with numeric feedback and no protected test
source; an unavailable environment must never masquerade as such an assertion.

Before a Build exists, the Console still lists the active Flow attempt under
Agent activity while execution details are pending.
When the same attempt acquires a Job, its reported messages replace that status;
absence of messages is not evidence that model execution has started.

A definitive Build preparation refusal is retained in the existing technical
stop journal and Run details as `execution_failure.preparation_failure`, even
when there is no Build or Job to link. The Run becomes `stopped` (shown as
blocked); no semantic failure outcome, replacement attempt or execution usage
is invented. Diagnostics use closed causes for an invalid Build request, a
mismatched Build configuration/source, or incompatible effective permissions. They contain no prompts, Context documents, protected tests,
credentials or provider output. Temporary unavailability and ownership/version
conflicts remain retryable; an unavailable acknowledgement is never proof that
an ordinary Build was not accepted. The reconciler log preserves a safe failure
classification rather than formatting the underlying private error.

Review's `changes_required` outcome returns the candidate to implementation with
safe findings, its accepted public bundle and the original acceptance contract.
Each pass freezes a new input generation and its own profile selection. The
admission-pinned base remains the source authority; explicitly selected Context
may carry an independently accepted candidate overlay from that same resource.
The Context candidate is frozen separately from code authority and proven only
through the configured input’s content-bound accepted result history. An unrelated
publication, a different repository or a substituted explicitly selected candidate
is rejected. Restoration checks the same frozen selection and source identities. Protected
test code is not forwarded to implementation.

A permanent `flow: Invalid` no longer leaves the Run `running` without work.
The current claim records a payload-free `flow_failure` checkpoint and changes
the Run to `stopped`, displayed as **blocked**. Run details show the failed node,
the phase (control, input preparation, Context preparation or node execution),
and a link to the exact Flow diagnostics. A rejected Context input additionally
retains its configured logical name as `context_input_invalid`, without copying
its body, storage path or backend error. Historical phase-only checkpoints remain
readable and keep their original fallback message. An expired profile-selection
window records `profile_selection_timed_out`; the UI asks the operator to cancel
that Run before starting a new one. Only an observed retained deadline produces
this timeout reason; budget or clock refusals are never guessed to be a timeout.
The same cause is retained when the deadline expires after asynchronous snapshot
or catalog reads, including the final check before publishing a profile choice or
selected-profile Build intent. Decision API journal publication uses the same
`verify_wait` classification, including initial signal preparation and the
unavailable-selector path. Recovery of a reserved request checks the same window
before recording an unobservable result, so that transition cannot erase a late
timeout either. The retained cause reaches Run details and survives owner recovery
without another provider dispatch or a replacement signal.
These late refusals create no attempt or Build;
recovery retains the recorded cause instead of repeating selection.
Deterministic gates record `node_execution_timed_out` when the owner observes
them past the frozen attempt deadline. A result observed exactly at the
deadline can still be accepted. The owner uses the time it observed the timeout
for the Run update and checkpoint, including when a snapshot read crossed the
deadline. The Run summary shows the gate and its limit from the checkpoint.
These details contain no provider output,
Context bodies or protected test code. No synthetic attempt or Build is created,
and usage is not charged. A control failure retains the actual owning Flow and
current cycle even inside nested calls; parent calls cannot replace those
coordinates with the root. The store independently verifies that exact failing
control position. Recovery preserves this checkpoint without repeated diagnostics;
cancellation remains available. Temporary store errors and stale ownership/version
conflicts keep their normal retry behavior.
Old running Runs are re-evaluated from their original history after a server
upgrade: a repaired rework path continues, while a remaining permanent failure
becomes blocked with its phase. This repair requires no pipeline dependency or
permission change and never rewrites a retained Flow or Run input.

When the ordinary Build Configuration's output capacity is smaller than the
frozen step request, preparation retains the first conflicting ceiling in
`FlowNodeStop.build_limit_conflict`: artifact count, artifact bytes, report
count or report bytes, in that order. It records the required and available
values and the exact limiting configuration reference and public name. This
check precedes private input reads and Build creation. The existing stop journal
preserves this evidence across recovery without dispatching a replacement Build
or charging execution usage.

In Run details, the Console shows that conflict in the resource-limit table
(`failure_context.limits`): **Requested**, **Available** and
**Limiting setting**. For example, a request for five artifacts against a
four-artifact configuration shows `5 / 4`, its name, version and ID. Here the
effective value is available capacity, not measured consumption. Publish a Build
Configuration with sufficient capacity or use **Review step executor** to open
that step's executor field and choose a compatible executor. Stand-managed Coder
capacity is repaired at startup as described below. No Build link is shown until
a Build actually exists. Historical generic refusals without this retained
evidence stay generic; the server does not reconstruct a cause from today's
catalog. The diagnostic contains only public configuration metadata and scalar
limits, never private inputs or protected test code.

If a saved active attempt is recovered after its original deadline and no Build
was accepted, its stop retains `dispatch_deadline_exceeded` in the same
`execution_failure.preparation_failure` field. Run details and the Console show
that the deadline expired before Build creation. Recovery keeps the original
attempt/input/deadline, creates no Build and charges no execution consumption;
repeated observation preserves the same cause. The lookup of an already accepted
operation precedes this timeout check, so an existing Build is still observed
under its retained identity, including recovery after a lost acknowledgement.

The authoring step's deadline covers project inspection, generation and its own
preflight, not only test execution. Reaching that deadline is retained as the
ordinary Job's `timed_out` reason and fails its Build. A retryable HTTP 503 while
delivering completion keeps the same persisted terminal request and lease
heartbeats active until acknowledgement or lease loss. It does not rerun test
generation. If final consumption is unavailable, the Factory owner records its
existing blocked diagnostic after confirming the Jobs stopped. Apply database
migration `0127_job_timeout_completion.sql` through the ordinary server upgrade;
both the server and Agent fixes are required. This changes terminal delivery,
not the published Flow contract or its frozen step budgets.

The standard Delivery test author has a fifteen-minute watchdog. Its single
configuration source is `test_author_budget.max_elapsed_millis` in
`deployment/local-stand/factory-delivery.json` (900000 ms). The writable Coder
has a separate one-hour `coder_budget.max_elapsed_millis` (3600000 ms);
short review stages and the
read-only Coder inherit the five-minute `stage_budget`. The installer derives the author capability,
its ordinary Job timeout and the Agent's elapsed-time permission ceiling from
that value. Repeated startup detects an older ordinary Job ceiling even if
the author profile already advertises the longer budget. The writable Coder's
token ceiling is separately set by `coder_budget.max_tokens` to 12000000.
Reviewer has a separate `reviewer_budget.max_tokens` ceiling of 3000000. The
protected-test author receives 3000000 from `test_author_budget.max_tokens`;
the CI-result analyzer and other roles retain the shared 1000000-token stage ceiling.
Token usage sums input and output tokens across the step's model calls; a
longer watchdog does not increase that separate token allowance. This raises the
writable Coder's previous 3000000-token allowance fourfold for the hour-long
implementation and its public checks. Cost and output limits retain their shared
stage values. Startup stages an additive profile when only the token budget has
changed; repeating startup remains a no-op. Existing published profiles, manually
configured Flow budgets and admitted Runs are not rewritten. Select the new
compatible Coder, Reviewer or test-author profile in the dependency preview and publish the
Flow and its Configuration to adopt the allowance for new Runs.

The author's increase covers the observed 1468845-token preparation that
completed successfully before Flow rejected its former 1000000-token allowance.
It preserves the fifteen-minute watchdog, permissions and the separate analyzer
budget. The current `delivery-tester-prepare` choice uses the new allowance;
historical compilers/profiles remain exact, including with read-only Delivery.

The one-hour Coder value also derives the ordinary Job timeout (3600 seconds),
its elapsed-time permissions and the installed Agent/Project access ceilings.
Startup detects an older fifteen-minute worker and stages an additive update;
repeating startup with the matching settings is a no-op. Published profiles and
already admitted Runs keep their frozen budgets. To adopt the longer budget in
an existing saved Delivery Flow, review **Update pipeline dependencies**, select
the compatible hour-long Coder profile, publish the Flow and its referencing
Configuration, and start a new Run. Rebuilding alone cannot extend an admitted
Run's deadline. Test generation remains at fifteen minutes; Reviewer, DevOps and
read-only Coder stages retain their five-minute budgets.

The writable Coder runs the project's public checks as part of implementation.
On every attempt, including rework, it must run existing applicable tests,
regression tests and the project's build, type and lint checks. For OctaCity
Rust and architecture checks, it prepares a fresh scratch workspace and runs
the checks from its `source` directory.

```sh
node /opt/octacity/ui-verification/prepare.mjs prepare-coder \
  /opt/octacity/ui-verification /workspace/source /workspace/scratch/coder
cd /workspace/scratch/coder/source
python3 tools/check_architecture.py
```

The preparer selects the verified, installed Octa sources using the copied
revision's `Cargo.lock` and attaches them read-only as `../octa`. Use a separate
scratch workspace for each revision. If the Octa pin changes, prepare a fresh
workspace from the updated source before rerunning checks. A missing pinned
archive reports `ui_octa_source_unavailable`. Append `--ui` when the selected
checks also need installed Node dependencies and generated API files. The Rust
and architecture path runs without generating OpenAPI. Copy only approved
source changes back for capture. The Octa link, tool caches and generated API
files stay in scratch. After rebuilding the stand, select the updated Coder
profile in the Flow dependency preview and publish the Flow and Configuration.

The structured `public_checks` array records one final outcome per required
check of the final candidate, with the command and its actual exit code.
Baseline runs, expected TDD Red failures and superseded attempts remain in the
execution log. Rerun the same check after a fix before reporting its new outcome.
Only a nonempty all-zero array permits independent review. A required check that
could not run uses `-1`. A missing or empty array also blocks the branch.
Delivery v6 through v10 return candidate defects to implementation. A required check with
the same failure on the original base, or a confirmed environment failure, ends
at `implementation_checks_unavailable` before rework or review. A confirmed
baseline failure appears in the Run summary with the command, exit code and
public diagnostic. Compare the same required command on both revisions in the
same environment before reporting `baseline_failure`.

Select the tests for the changed behavior before running them. Use explicit test
modules when discovery would also run unrelated host, full-checkout or live-service
tests. Keep those runs in the journal and execute required host checks in their
supported environment. The guest source projection can lack Git metadata and has
its own disk and process limits.

The rebuilt Delivery guest exposes its pinned Cargo, rustc and rustdoc on the
default `PATH` from the first Coder command. They resolve to the installed toolchain
under `/opt/octacity/ui-verification/rust/bin`. UI preparation still uses that
toolchain for its offline API export. For an existing Configuration, publish a
version whose root Flow uses the typed blocker contract from Delivery v6 or later
and whose Coder profile uses the rebuilt guest. Start a fresh Run from that
version. Legacy Flow versions keep their original result contract.
The Coder captures unchanged snapshots as well, allowing an unavailable check
to be reported before any edit. Empty source changes no longer mask `-1` behind
a capture error. Rework can retain a verified empty incremental patch alongside
the cumulative changes from the original base. The Build record preserves the
empty patch's exact size and digest. The review card explains that the attempt
made no further edits and offers the candidate bundle. Path, byte and secret
policy, public checks, review and protected validation still apply.
Startup detects older Coder capture
policies and installs an updated compiler capability; published historical
bindings remain intact and a second startup is a no-op.
Review rework receives both the public Reviewer result and previous Coder result
as `public_feedback` artifacts. The Reviewer includes `public_check_failures`
with the command, exit code and bounded diagnostic for each failed/unavailable
public check, even when `findings` is empty or the failure predates the candidate.
The field is optional for historical reports. Missing old diagnostics are not
reconstructed from private traces. At most 32 diagnostics of 2048 UTF-8 bytes
each are retained; they exclude credentials, environment values, private paths,
source excerpts, raw logs and stack traces. Protected test code and inventory
are excluded from this feedback.
The standard Flow allows five implementation passes (four repeat transitions),
editable in its transition settings. The full Delivery presets reserve 128 total
node attempts so repeated implementation, review and protected validation fit;
this is a separate editable Flow budget, not 128 Coder passes. A lower manual
budget can stop execution earlier. Existing admitted Runs retain their original
settings; a rebuild does not change their retry allowance.

A Run waiting at an operator-bound close gate accepts **Operator reason** even
when its summary has no `human_actions` entry. The pinned operator binding,
active attempt and exact action observation govern the request. While that
observation is loading or unavailable the selected response form stays disabled.
After a response is recorded, that form stays disabled and explains that the command awaits the
execution owner, including after reopening the Run before reconciliation.
**Command target node** remains available so the operator can select another
active or retryable step while the recorded decision awaits reconciliation.
Returning to the recorded step does not permit submitting the decision again.
Server-side version and eligibility checks remain authoritative.
Human responses remain valid after the execution and ownership deadlines stored
on older steps. PostgreSQL recovery accepts those recorded responses while
retaining their exact attempt, schema and audit proofs. Updating the server
allows reconciliation to consume an already recorded close request; the operator
does not need to resubmit it. A response receipt confirms recording, while the
Run reaches its final state when the execution owner consumes that response.
Use **Review escalation request** and confirm, or request cancellation of the
Run. Closing records failure; it never approves code or bypasses validation.

The shared `public_check_resources` reserve 4 GiB of memory, 4 GiB of writable
workspace and 256 processes/threads; the
descendant ceiling is derived as 255. The installer carries these permissions
through the Coder, Reviewer and test-author compilers, their ordinary Builds, the Agent
policy and the offered Delivery access profile. These are stand defaults, not
requirements imposed on a project's language or test framework. They address
Node heap exhaustion and thread-start failures observed with the inherited
1 GiB/64-process environment. Increasing time alone does not fix those failures.

The writable byte allowance is a Job-wide disk allocation, distinct from RAM,
host free space and result byte limits. After accounting for materialized inputs,
Microsandbox assigns half the remaining growth allowance to `scratch` and shares
the other half between `output` and all writable source roots. Adding approved
source directories therefore does not reduce the private compiler/cache space.
For tiny quotas the split reserves at least one MiB per root; admission refuses
a quota that cannot provide that minimum. The sum never exceeds the Job limit.
The former
1 GiB allocation left about 480 MiB each for `scratch` and `output`; target API
compilation filled both and retried until the author's deadline. The UI
baseline/candidate worker uses the same public-check memory/disk declaration and
retains larger template allowances consistently in both permissions and its Build.
Startup checks actual author/Coder/Reviewer and baseline/candidate verifier Build
capacity as well as advertised permissions. If a retained verifier advertises
more memory or disk than its pinned Build provides, startup installs compatible
bindings additively, even when the script and guest image have not changed.
Old Run bindings remain intact; repeating startup with the repaired catalog
does not publish more Builds. The private Factory Agent profile retains the last
installer-managed value in `delivery_managed_disk_bytes`; it is installed
atomically with that profile and is not passed to the Agent executable. Subsequent
increases apply only while the current value still equals the retained managed
value. An explicit disk limit in an older profile without this marker stays
manual. If it is insufficient, startup reports the required and available bytes.
Historical Builds and Runs retain their limits.

The preparer emits only `ui_workspace_exhausted` for a filesystem `ENOSPC` or
compiler/generator capacity failure. Baseline and candidate reports retain
`workspace_exhausted`, producing `blocked` with a workspace-specific explanation;
compiler output, source paths and protected test text remain private. Commands
use the explicit `v3` report contract; retained `v1`/`v2` contracts keep their
original schemas and continue rejecting newer reasons. A terminal
Job timeout is separately retained as `execution_timed_out` through the stop
receipt and Run details, even if terminal consumption is unavailable. Earlier
retry timeouts are not attributed to a different failure of the latest Attempt.
Older receipts remain readable without inventing a cause or zero consumption.

The `protected_tests` author runs its own preflight/self-checks alongside Codex.
Linux `RLIMIT_NPROC` counts threads as well as processes for that guest user, so
the inherited 64 limit could prevent a Playwright worker from starting. A neutral
one-worker test in the same guest and Codex workspace sandbox reproduced the
hang with 38 background threads at 64; the same fixture completed in under one
second at 256. No project or protected-test source was used in this probe.
Author preparation now shares the public-check resource declaration while keeping
its fifteen-minute budget. Startup also detects a stale 1 GiB author Build even
when its profile already advertises the new resources. Upgrades retain existing
profiles and frozen Runs; review the new Tester profile in **Update pipeline
dependencies**, then publish the Flow and its Configuration for a new Run.

The read-only Reviewer shares these public-check resources and an independently
qualified worker while keeping its five-minute stage budget. It prepares a
scratch copy using the supplied offline UI pack before running public checks;
the clean candidate snapshot intentionally contains no `node_modules`. Network
package installation is not an environment preparation fallback. Public checks
use installed `node_modules/.bin` or Node entry points directly, avoiding
Corepack/package-manager bootstrap downloads. Read-only
source permissions and independent protected validation remain in effect.
The UI verification guest also installs Python 3 and its standard library at
image build time. Project tests may spawn `python3` from Node; runtime package
installation and network access are not required. The image build checks the
interpreter alongside Git and the namespace tools. This supplies a dependency
needed by the repository's public checks; it does not choose a test framework for
other projects. Reviewer instructions describe these installed tools accurately
and run the project checks sequentially within the assigned CPU/process budget.
They distinguish runner timeouts and process/thread exhaustion from code defects
instead of asking development to fix an overloaded test environment.

The offline pack's version-3 manifest freezes the OpenAPI exporter's in-repository
compiler inputs from Cargo's `export_openapi.d`, alongside the UI dependency and
JavaScript generator inputs. The same build exports the OpenAPI document and its
dep-info: the verifier does not maintain a list of Rust source directories.
Transitive application/domain constants, operations, parameter definitions and
files loaded through `include_str!`/`include_bytes!` are covered. Participating
package manifests, the workspace manifest, `Cargo.lock` and `rust-toolchain.toml`
are also checked. Matching inputs reuse the installed generated contracts. A
different producer or JavaScript generator triggers generation from a disposable
copy of the exact selected source: `cargo run --offline --locked` exports that
revision's OpenAPI, then its own UI generator consumes the exported document.
Both compatible implementation edits and real API changes therefore use the
target revision's contract, without requiring the project branch to match the
stand's Rust sources. UI dependencies must still match the installed lockfile.

The compiler and registry packages come from the pinned image. For target
generation the preparer reads the local `octa-runner-protocol` version from the
checked revision's `Cargo.lock` and attaches that version's read-only sources.
Cargo checks the remaining path dependencies against the same lockfile. The image
contains the stand's current pin and the checksum-verified source snapshots
listed in `deployment/local-stand/delivery-octa-sources.json` from the same Git
revision as the Docker context. On a cache miss the builder creates a private
source directory and extracts each verified Octa version into its own child
directory. For OctaCity Delivery the installer also reads `Cargo.lock` from
the exact Git commits resolved from the Repository's allowed references and from
`--source-revision`, when supplied. Only these lockfiles enter the additional
Docker build context. The builder adds their crates.io packages to the stand
registry snapshot alongside the existing historical packages from
`deployment/local-stand/delivery-cargo-compat.lock`. Packages already covered by
the stand or compatibility lockfile are reused. The builder tries its local cache
first and verifies additional archives against the locked Cargo checksums.
Different target lockfiles change the verification image identity. Runs already
admitted keep their exact image pins, and the validation Agent restores those
images from their original archives.

Run the Factory installer again if a selected reference moves to a revision
requiring packages absent from the installed image. For a historical revision
using another Octa version, its checksum-verified source snapshot must also be
available in `delivery-octa-sources.json`. Cargo keeps the target lockfile intact
and verifies offline using one build worker, a private writable Cargo home
and temporary build output. The verifier removes build output and dependency
links after generation and discards an incomplete checkout on failure. The original source and
installed dependencies/generated files remain unchanged.

When Cargo fails, the preparation command includes its exit code or termination
signal in the execution log. The verifier still reads the single reason code
from stderr. Compiler output stays inside the preparation process.

`ui_verification_timeout_millis` in `deployment/local-stand/factory-delivery.json`
defaults to 300000 ms. It sets the installed UI verifier's Build timeout,
elapsed-time permission and the budget proposed for newly resolved Delivery
steps, including values below the previous 60-second default. The shared
`public_check_resources` field excludes time. Baseline and candidate UI checks
share the setting because both can need a cold export. Each command prepares
one source tree for its primary and supplemental checks. The command caps
preparation and checks by the configured limit and reserves 10% of the shortest
remaining window allowed by the authorized elapsed time, the Flow node deadline,
and the live Build deadline. The Agent passes the Build deadline in the runner's
Start message when the installed verifier opts in. Source and backend
preparation have already used part of that time. A preparation
timeout is reported as `preparation_timed_out` when the command can publish its
report. Ordinary checks without UI preparation retain their existing timeout.

Delivery preset `v5` shows `octa_source_unavailable` and `api_export_failed`
in candidate verification results and in the Run when operator input is required.
It accepts the new candidate report contract. The installer also offers the
previous report contract for older presets and published Flows. That contract
uses the original reason codes and records the precise reason in the command
diagnostic. Both report contracts share the same timeout and verification logic.

The installer publishes new command and Build bindings additively. A published
Flow can admit further Runs using its previous command contract while that
implementation and its pinned plugins remain installed. Authoring offers the
current command. A compatible rebuild can continue to serve the same logical
contract with one current implementation. Delivery retains full previous
declarations for baseline and candidate verifiers, including ordinary, UI and
diagnostic variants, and for the author and reproduction commands of imported
packs. If an upgrade changes the executable under the same authoring alias,
the installer also keeps an exact reference for the retained command. That
reference is available to old Flows and stays out of new authoring choices.

Older installations may have stored only the physical command selection. At
startup the installer looks up its full logical declaration in the private
runtime catalogs retained under `evidence`. It restores one valid archived
contract for the exact Build, tool, plugin, policy and compiled task.
The shared local-stand state writer stores each snapshot as private UTF-8 JSON
with sorted object keys and a trailing newline. Identical bytes reuse the
original file. The writer and recovery reader enforce the same archive size
limit, and recovery continues to recognize older snapshot filenames.
An absent optional field and an explicit `null` describe the same typed record.
A selector with `task_digest: null` leaves the digest unspecified, even when the
installed command has a static task digest. Recovery resolves an unspecified
digest against the command profiles in that archive. The restored declaration
pins that digest and must match the installed historical command. An absent
or ambiguous declaration leaves the physical history intact for already admitted
Runs. A fresh admission that requires the missing logical contract reports
`execution_contract_unavailable`. Recovery keeps the recorded retirement
order of legacy selections and the order of existing logical declarations.
Equivalent legacy markers use their first recorded position. Recovery removes
all copies of those markers once every required declaration is restored.
Reactivating an exact verifier removes equivalent markers for that selector,
including `task_digest: null` markers whose archives are still unavailable.
The installer uses `octacity-server factory-command-selections` to resolve exact
task digests during redeclaration, recovery and filtering. A selector with an
omitted digest resolves when the remaining fields identify one command. If two
commands share those fields after an update, the installer first pins the
existing implicit bindings against the pre-update inventory. It then declares
the new command with its own digest and keeps the retired command in history.
Reinstalling the same compiled verifier reuses its existing registration.
Both readiness and reinstallation treat omitted `facts` and
`inputs.capture_tool` fields as equivalent to explicit `null`. These fields
can be absent in a baseline verifier; candidate bindings keep their exact
facts and capture tool. When the command profile and normalized binding match
an installed verifier, the installer reuses it directly. It resolves compiled
task digests for differing command profiles on the same toolchain.
Distinct compiled tasks can coexist on the same Build, even when they use the
same Octafile. A conflicting protected input or result binding for the same
compiled task still fails installation. When the plugin
or observation schema filters out a verifier, declarations pinned to its digest
leave the active catalog even if a different verifier shares the other fields.
The full installation input remains available in the catalog archive. Recovery
groups declarations by the resolved command before comparing their archive
digests. The restart check uses the exact selector from each current declaration
to verify its script and resource limits. A historical profile with the same
Build and executor cannot satisfy the current verifier's readiness check.
Legacy selections predate the full retirement records written after the format
change. When archives return over several starts, recovered entries still named
by legacy selections anchor that part of the order. A Build reactivated and
retired after the format change keeps its later priority when another legacy
archive arrives.

Updating an ordinary command dependency keeps the authored disk and elapsed-time
limits of the step, Flow and admission policy. Direct replacement of a bound
ordinary command keeps the step's disk and time limits. Binding the first
command can initialize the step's request from its declared resources. Both
editor paths apply the same step rules and can increase the output budget to
cover the new command's declared artifacts and reports.
At admission the Server freezes the elapsed ceiling from the qualified command.
A Flow with only exact command bindings reads that ceiling from the installed
catalog independently of AI Runtime settings. A Flow with logical bindings needs
the configured Project catalog. The signed Job uses the shortest of the installed
Project ceiling, the installed Agent/backend ceiling, the step budget and the
admitted permissions. Runs admitted before this field was introduced retain
their original execution intent.

The Agent and Project access ceiling use the same qualified runtime catalog.
An independent ordinary command may contribute to the Project access ceiling
without changing the Agent limits needed to install Delivery.
Historical verifier observation schemas and role bindings whose exact compiler
is unavailable cannot raise today's requested limits. The Agent preserves
manually configured disk and execution-time limits and reports the required
and available values when either is too small. New bootstrap profiles record
which limits they set. An older explicit limit without a marker stays manual
even when it matches the bootstrap value. A successful reconciliation that
observes a manual change removes the old marker, so a later manual return to
that value stays manual. To change a limit or take ownership at the current
value, make a private copy of the installed `config/factory-agent-profile.toml`.
Edit `disk_bytes` or `elapsed_millis` under `factory_permissions.resources` in
that copy and remove the corresponding `delivery_managed_disk_bytes` or
`delivery_managed_elapsed_millis` marker. Supply the reviewed copy and the
complete current catalog through the
[explicit Factory installation update](#select-an-operator-owned-factory-installation).
On the default stand, the installed catalog is
`config/server/factory-profiles.json` under the stand root.

Protected verification runs preparation inside its existing process/mount
namespace before staging any test files, hiding the protected input root and
result directory. Checks mount the resulting tree read-only and use separate
scratch directories. Project exporters and generators cannot read protected
tests. The baseline Run summary distinguishes a missing locked Octa snapshot
(`octa_source_unavailable`), a failed locked OpenAPI export (`api_export_failed`),
unavailable installed tools (`toolchain_unavailable`), and a failed UI generator
(`generated_contract_mismatch`).
These are environment failures. Reports carry closed reason codes and omit raw
compiler or generator output. Version 4 of the UI baseline report admits the two
new codes. Older candidate reports keep their original schema for existing gates
and use its corresponding categories. The command diagnostic retains the
precise code. Previously installed commands and their report versions remain valid.
Version-1/2 toolchain manifests require a rebuilt image for API regeneration.
Rebuilding the stand supplies these tools for newly resolved Delivery presets.
Use **Update dependencies** to adopt revisions of the existing logical verifier.
Delivery v5 and v6 share the verifier with precise environment diagnostics. A
clean OctaCity stand selects **Ticket delivery · OctaCity (v9)** with the
`delivery-candidate-repository-checks-isolated-v2-ui-tester-assertions` verifier.
It falls back to v8 or v7 on older Server versions.
Other repositories use **Ticket delivery · v10** with the verifier shared by v6.
If v10 is unavailable, setup selects a compatible v6, v5, or v4.
Stand setup registers the repository-check verifier used by v7 through v9 only
for the OctaCity repository. When Server
offers v7 through v9 for that repository, setup matches the command identity, its managed
major version and the exact report reference advertised by the preset,
including its digest.
If the compatible verifier is missing, setup reports the required command
and report before publishing the example. Older Server presets remain available
for legacy installations.

The Delivery plan, verifier program, example, completion criteria and
installation schemas come from the Git snapshot used to build Server. The
packaged Server exports the expanded schemas and their canonical digests with
`factory-delivery-schemas` without starting services. This includes candidate
capture, protected test handoff, test observation and command parameters,
validation facts and reports, and PR receipts. Older verifier report versions
keep their original references. Before reusing a repository verifier, setup
checks the same command identity and major used by Flow publication. It also
checks the selected output metadata, runner mode and paths, protected
entrypoints, isolation, the ordered plan, the exact report reference and the
`repository_target_results` setting. The packaged Server's offline
`factory-repository-verifiers` command reads the same invocation format used
at dispatch. Setup checks the runner digest against the build's Git snapshot.
Server prefers the metadata on the alias named for the exact tool. Other
aliases can still label the tool. Setup repairs stale metadata on the managed
alias. Setup reserves aliases owned by a different logical declaration across
Builds and runner revisions, including declarations with the same identity
and major but different contract terms. It also checks the Project's existing
command and policy aliases. If either alias belongs to a different capability,
setup allocates a separate pair and preserves the existing references. A policy
alias with `metadata: null` is reused just as when metadata is omitted. Before
reusing v7, setup queries the same Server authoring capabilities
used to publish the Flow and requires one exact compatible command. If the
managed logical contract has competing current commands, reinstalling it
retains the older exact bindings and advertises one command. Saved Runs keep
their pinned commands. An unchanged installation without a repository-specific
check plan skips the schema export.
The verifier runs the mandatory commands on the materialized candidate after review and
then checks the retained protected inventory. Repository commands require a
separate namespace that hides the protected inputs and output directory.
Before preparing a new Build for a repository check plan, Server verifies that
the pinned command opts into isolation. This also applies to a retained
command. The verifier rejects an incompatible plan before reading the inventory
or executing any check. The OctaCity repository can be
registered with its HTTPS clone URL ending in `.git`. The verifier needs a
read-only view of the full candidate tree. The verifier runs each declared test
module separately. An empty or entirely skipped module blocks publication.
Timeouts and signal termination make the class indeterminate. The v3 verifier
report retains the individual results, including results before the interruption.
If a pinned verifier is incompatible, Run details shows why it was stopped,
including missing isolation or a missing or empty list of target results from
an older verifier. This also applies when the verifier report is attached as
evidence. The pinned schema still rejects empty target lists and the diagnostic
preserves any more specific error about missing or repeated checks.
Close that Run and publish a corrected Flow and Configuration before starting
a new Run.
Delivery v9 and v10 raise the elapsed-time limit to 60 seconds for deterministic
gates with the original one-second default. On an already running stand, use
the existing Delivery Configuration's ID to apply this budget update and the
Reviewer final-check rule to the existing Flow:

```sh
tools/factory-stand --update-delivery-review <configuration-id>
```

The command validates both drafts and publishes new versions under the same
Flow and Configuration IDs. It changes deterministic gate limits of exactly
1,000 ms and preserves all other budget values, profile bindings and operator
instructions. Existing Runs keep their pinned versions. If publication stops
between saving the Flow and saving the Configuration, rerun the command to
reuse the exact saved Flow. A different newer Flow requires operator review.

To adopt the repository check plan on a configured OctaCity stand, rebuild the
stand and open **Ticket delivery · OctaCity · v9** from the example picker.
Select the OctaCity repository and the installed verifier with the
`factory.base.protected_validation_report` v3 contract. Carry over the executor
profiles and custom limits you need, publish the Flow, then publish a new version
of the existing Configuration that pins it. Startup retains existing
Configuration and verifier pins for saved Runs. A retry in an older Run keeps
its pinned budget.

##### Project-managed Delivery verification

**Ticket delivery · Project environments · v16** is the opt-in Delivery
preset for reviewed Project environments. Publish the commands' ordinary
Build Configurations with an `environment` selection before resolving the
example. Each selection names one immutable Project policy version and maps the
command's Pipeline node to an `environment_bindings` entry. The entry specifies
the exact execution template, platform, image digest, dependency inputs,
allowed sources and preparation ceilings. The Server checks the installed
command and returns `/commands/<alias>/environment` when its Build has no
compatible selection. Resolution produces an ordinary Flow draft with exact
Build pins. Run admission retains those choices through the same dependency
snapshot used by other Project-managed Builds.

On an OctaCity installation, `octacity_verification_environment` in
`deployment/local-stand/factory-delivery.json` provisions a prebuilt offline
environment from the existing verification guest. In the v16 example choose
the baseline and diagnostic candidate verifier whose command identities end in
`-ui-tester-assertions-project-offline`. Select the existing Tester profile
that produces their protected test inventory. The same pinned installation
provides the locked UI packages and Chromium, a Cargo registry snapshot and
the Octa source checkout selected by the tested revision's `Cargo.lock`.
The verifier exposes the prepared checkout and its Octa sibling read-only.
Each check invocation receives a private Cargo home and target directory and
can run scoped `cargo test --locked --offline` or the installed offline UI
commands. The Build has networking disabled and the preparation contract has
an explicit empty dependency set. A changed lockfile that requires packages or
Octa sources absent from this image needs a matching reviewed environment.

To adopt v16, review the draft's existing executor choices, source scope, time
and disk limits. Carry over your manual limits when publishing a new Flow,
then select that exact Flow in a new version of the Delivery Configuration.
The installer offers the bindings alongside the existing commands. Its
ordinary seed still selects the established Delivery example. Existing Flow
versions and Runs keep their original commands and limits. A different stack
can use the same v16 graph with its own reviewed Project policy, Build
Configurations and installed verifier commands. Drafts resolved from v16 retain
the Project environment requirement on both verifier steps. Replacing a
verifier Build still requires a reviewed binding to its single Pipeline node,
checked at Flow publication, readiness and fresh Run admission. Readiness
checks that binding even when the verifier step is on a conditional branch.
For a previously published v16 step whose installed command declares the
requirement, readiness uses that command's contract. A custom v16 verifier
without either declaration can adopt the requirement by resolving the preset
again and publishing a new Flow version with its existing settings and limits.

**Ticket delivery · Project checks · v17** selects the installed baseline and
candidate commands with the `-project-checks` suffix. Both commands must use
the same Build version, its single Pipeline node, plugin, protected-test author and
isolated verifier settings, including the same ordered check plan and
Octafile execution settings such as the task timeout. Setup,
preset selection, draft publication and fresh Run admission use the same pair
identity. Before reusing the installed offline verifiers, setup reads the
exact Pipeline and Project policy versions pinned by the Build. It verifies
the invocation on the single Pipeline node, the complete reviewed offline
environment binding and that the Build has networking disabled. An enabled
network or a different task or policy contract requires a new
installation binding. Setup also checks the v17 candidate report and facts
against the Server's exact schemas. A baseline with offline UI preparation requires observation report
v5 for new v17 selections. A published v17 Flow with a v4 baseline remains
eligible for new Runs and updates to Configuration limits using its pinned
command and original report. To roll back a Configuration, select the exact
published Flow version in the same Project. The Server verifies that publication
before accepting its v4 report. Previewing a Configuration with a current v5
report checks the expected version without loading the previous Configuration
document or the published Flow for report compatibility. Previously admitted
Runs retain their pinned commands and reports. Draft publication, readiness and fresh admission
qualify the reviewed environment on the selected Pipeline node for both exact commands, including
the dependency adapter and the installed origin allowlist. In readiness, the
environment appears on the verifier steps after the Build and Pipeline visibility
checks. Both steps share one structural and source-authority qualification of
the Build. Each step is still checked against its own command. Managed Source and PR
rework use the same installed Factory catalog as manual admission. Execution uses the verifier bindings frozen in the Run,
including when both logical commands resolve to the same replacement Build.
The OctaCity installation declares its offline Rust and UI commands in
`octacity_verification_checks` in the same installer configuration. The installer
reads the environment name and check plan from the Server build's Git snapshot.
Local operator limits still apply to the installation. These commands run in the
selected environment on the baseline and on the independently reviewed
candidate. PR rework verifies the replacement candidate
in the same candidate step, with the original protected test inventory and
fresh dependencies for its exact revision.

Project checks are argv vectors selected from trusted installed commands.
Use a unique class for each check, distinct from the classes reserved by the
protected-test author. The verifier records candidate outcomes by class. In
Run details, open the `tests_on_base` Build and download `baseline.report` to
see `test_classes` when a Project check blocks the baseline.

A check's default failure exit code is `1`. A reviewed verifier declaration
can set `check_failure_exit_codes` by class, for example
`"check_failure_exit_codes": {"repository.make": [2]}` for a failing Make recipe.
Use codes from `1` through `125` and the same declaration in both commands.
The verifier preserves recognized environment failures, including missing
executables, linkers, the Rust standard library for the selected target, and
missing modules. Cargo classifies diagnostics in text and JSON, including
colored output. Compiler errors, a malformed manifest, a missing package selected
by `cargo check -p`, a missing Cargo `bin`, `example`, `test`, or `bench` target, a missing workspace member
or local path dependency inside the checkout, and a missing, invalid or outdated
`Cargo.lock` are source defects. If offline OpenAPI preparation confirms one
before the commands start, such as a removed exporter example or package, the
report records `source_preparation_rejected` and leaves every unexecuted check
indeterminate. In the candidate report this reason comes from the pinned
Project check plan and is available without a separate diagnostics switch.
A failing lockfile parser process leaves the check indeterminate with a toolchain
reason. For `node --test` and `nodejs --test`, at least one test worker must report a
passing test. Empty test files, discovery with zero tests and suites with every
test skipped fail the required check. The verifier reads option syntax from the
installed Node executable and leaves an ambiguous invocation indeterminate.
Both Node aliases use the verifier's own runtime from the pinned guest image.
An explicit executable path must resolve to that same Node. A different
executable leaves the check indeterminate with `assertion_result_missing`.
The verifier admits test-selection and reviewed runtime flags, including
`--max-old-space-size=256`. Put setup imports and hooks in test files so they
run in the isolated workers. A command that requests parent-process setup,
preloads, or a Node configuration file remains indeterminate.
An explicitly selected file missing from the checkout is a test load failure,
including broken symlinks, symlinks from the checkout to external files and paths
with an ordinary file in place of a parent directory. A separate bounded channel
carries the verifier's verdict. The launcher
discards ordinary `stdout` and `stderr` and keeps its worker failure classifications
from Node's test events. A missing completion
report leaves the result indeterminate. Node option aliases and `--test=true`
use the same test evidence. A `--test` argument after a regular script's path belongs to the
script. The reporter keeps module loading failures, missing browsers and worker
interruptions distinct from failed assertions. Timeouts and unknown execution
failures remain indeterminate. The report retains closed reason codes and omits
raw compiler output. The verifier supplies verified package files read-only through
`OCTACITY_PREPARED_DEPENDENCIES` when the selected Build declares dependency
inputs. Its public commands cannot see the other protected inputs. A baseline
with a missing or failed Project check cannot open implementation. In newly
published v17 Flows, a confirmed candidate failure can go through defect classification
even when the source rejection prevented protected tests from running. Those
tests remain indeterminate until they run successfully on the replacement.
Candidate publication and updates to an existing PR require the exact candidate's fresh
independent review and passing verification, including every required Project
check. Changes to declared lockfiles trigger qualification for the candidate's
own bytes while retaining the approved toolchain and source policy.

To adopt v17 on an existing stand, review a draft for the same Project and
repository. In `tests_on_base` and `protected_validation`, select the matching
installed `-project-checks` commands. Confirm the candidate report, publication
target and protected-test author, and carry over your manual time and disk
limits. Publish a new Flow version and select it in a new version of the
existing Delivery Configuration. Use that Configuration version for future
Runs. To roll back future launches, select the earlier published Configuration
version. An already admitted v17 Run still requires its original v17 runtime,
dependencies and evidence.

An optional installed reproduction pack can be selected in v16 or v17 with
its original Build. The Project environment prerequisite applies to
`tests_on_base` and `protected_validation`.

For a different stack, publish a reviewed Project binding and verifier Build
as in the [Node.js example](factory.md#nodejs-verification-with-a-pinned-package).
The Project operator selects the commands and the registry origins. The
Server downloads and verifies only the declared files when the selected Build
needs them. The Build and verifier keep their configured network isolation.
Check [preparation diagnostics](factory.md#diagnose-a-preparation-refusal) for
a refused Build or a failed verification class.

For acceptance, publish v17 in two disposable Projects with separate state.
Run the OctaCity plan and a non-browser Node.js plan through enrolled Agents.
Retain the baseline and candidate reports and the draft PR receipt for each
Run. For the plan with declared packages, confirm the baseline and candidate
retain the same verified package when their lockfile inputs match. Use the
[legacy image recovery check](#verify-legacy-image-recovery-in-a-disposable-environment)
to confirm an earlier Run resumes through both Agents after a restart.

##### Retained installation and execution diagnostics

If stand setup published the initial Delivery Flow and stopped before creating
its Configuration, rerun setup. It pins the saved Flow version and uses its
admission budget and concurrency ceiling. The recovery skips preset resolution
and Flow publication, including after an upgrade that offers newer presets.

When Server stops a Run because it rejected the Codex execution journal, Run
details shows the reason saved with the failed step. It distinguishes missing
redaction, invalid record format, incorrect event order or timestamps, and a
mismatch with captured provenance. Older Runs without a saved detail show the
general journal rejection. The reason contains no journal text. A compatible
Octa Codex plugin masks fields containing credential markers before writing
and hashing the trace, including markers in command output copied from source
files and documentation. Server still verifies the resulting journal.

Reviewer reports may include the optional closed `preparation_failure` field.
Examples admitted by the review schema are
`toolchain_unavailable`, `check_dependency_unavailable`,
`generated_contract_mismatch` and `check_timed_out`. Reviewer reports the final
outcome of each public check against the same candidate. A corrected rerun that
verifies the same condition can supersede an earlier failed invocation, which
stays in the execution journal. An unresolved code, type, lint or assertion
failure keeps its positive exit code in `public_check_failures`, sets
`public_tests` to `violated`, and retains a bounded public diagnostic even if the
defect predates the candidate or `findings` is empty. Unavailable final checks
use exit code -1 and `indeterminate` with a matching preparation cause.

The current Delivery `review_environment_gate` first validates the exact review
input, candidate identity and freshness. An explicit environment cause or an
unavailable check takes precedence and ends with `blocked`; the closed cause is
copied into Run details and rendered by the Console. A recorded positive check
exit returns to `implementation_rework_entry`, even if the agent incorrectly
labelled its aggregate `public_tests` as `indeterminate` or `satisfied`. The
existing public report artifact reaches Coder as `public_feedback`; protected
test source and inventory remain excluded. Other genuinely uncertain review
criteria can still request a human decision after public checks succeed.
The trusted publisher separately checks the original review's environment cause
and per-check exits before creating a PR, including after human approval. A
hand-authored gate or an inconsistent aggregate `satisfied` flag cannot suppress
those recorded failures. Historical reports without these optional fields retain
their original quality checks.
Historical reports without a specific reason keep the generic unavailable-check
explanation; private traces are not mined to fabricate public diagnostics.

An environment rebuild stages a new immutable Reviewer capability and profile.
Adopt that profile and its output schema through the dependency preview before
publishing a new Flow/Configuration. The preview updates bindings and schemas;
it does not replace operator-owned graph topology. A saved Flow that still
routes `review` directly to `code_review_gate` must adopt the current Ticket
Delivery graph with `review_environment_gate` between those steps. Resolve the
current preset into a reviewed draft, retain the selected repository, access
restrictions and other manual settings, then publish its Flow and Configuration.
Already admitted Runs keep their pinned graph; rebuilding or updating profiles
cannot reroute a Run already waiting at an old human gate. No current Run is
started, approved, cancelled or rewritten by these code changes.

The same policy file sets `candidate_patch_max_bytes` (4 MiB) for the retained
review diff; capture installs its output grant and preserves older immutable
capabilities.

New standard Delivery environments use byte budgets rather than tuning a file
count for each step. `resources.disk_bytes` bounds writable workspace capacity;
`outputs.max_artifact_bytes` and `outputs.max_report_bytes` bound aggregate
published bytes in their respective categories. The ordinary worker also retains
its individual-file byte ceiling. These storage budgets do not measure cumulative
read/write traffic: rereading a file does not consume additional disk capacity.
The permission editor exposes the two aggregate byte budgets and derives its
technical counts from the selected environment; it has no file-count inputs.
The installation selector in a Project access policy only filters editing
suggestions. With no selected environment, editing a saved byte budget preserves
its known positive technical count instead of treating the empty filter as a
zero grant. Clearing bytes still disables the category and sets its count to
zero; reentering bytes in that draft restores the known count, or uses a positive
count from the selected environment. The cleared field stays visible for reentry.
In a Flow draft, this restoration memory belongs to the stable editor identity of
the individual node. Switching steps does not transfer counts or expose another
step's cleared byte fields; returning to a step restores only its own counts.
Removing a referenced runner clears that binding without assigning the removed
runner's editing identity to its dependent steps, even when those steps are
rebuilt during the same edit. Unique node keys reconcile these surviving rows;
ordinary renames retain their existing editing identity. When a structural edit
leaves ambiguous keys, an unmatched row gets fresh editing memory rather than
borrowing a deleted row's counts.
The memory exists only for the mounted editing draft and is discarded when that
draft is closed, so reopening it does not restore counts absent from saved data.
Server validation remains authoritative; the editor does not infer new execution
authority from an unselected filter.

`tools/local_stand_output_limits.py` owns the internal safety guard of 4096
artifacts and 4096 reports per Job. It limits file/metadata overhead independently
of bytes, without coupling capacity to the number of outputs a particular step
currently emits. Zero bytes disables that category and sets its technical count
to zero. The installer applies the same guard to new role grants, ordinary Build
capacity and the Agent's general maximum; it merges role requirements into the
local Factory Agent policy and the installed Delivery access ceiling. Count fields
remain in signed/persisted contracts for compatibility; existing Run snapshots and
published profiles retain their exact original values.

Startup also checks actual installed worker capacity, including byte ceilings.
It installs a separate sufficient worker configuration, preserves the old one
and advances the compatible execution binding. For DevOps, startup checks the
Build selected by the current `delivery-devops` contract, including artifact
and report counts and bytes. DevOps gets its own compatible source-free Build
using the Triage guest, with no repository checkout. The installer leaves the
old Triage Build and the execution binding of every admitted Run in place.
New Runs from a Flow with the matching logical DevOps contract use the updated
Build. A Flow that pins an exact Build can adopt the new one through **Update
pipeline dependencies**. A Run that already stopped on `prepare_pull_request`
still has its original binding.

The ordinary Project policy supplies another ceiling. Insufficient capacity there is reported as
`build_configuration_invalid` before Build creation. The local Factory Agent
policy is independent again: a smaller local grant refuses signed execution
before the model starts. Even when the catalog is unchanged, startup checks and
stages an Agent-only installation update if these local requirements are stale.
An identical restart causes no further update; larger existing local grants and
unrelated Agent settings are retained. A smaller manually configured local byte
ceiling is not widened: preparation reports its field, requested bytes and
available bytes before publishing the Agent update. Review the role's byte
budget or the installed local authority explicitly.
This includes `factory_permissions.resources.disk_bytes` in both writable and
read-only Delivery. Zero or an insufficient manual workspace ceiling fails
preparation with `disk_bytes`, required bytes and available bytes; no replacement
Agent profile is published. A sufficient manually configured ceiling, including
one larger than the role requirement, is preserved unchanged.

Delivery startup reads the current policy through
`GET /api/v1/projects/{project_id}/policy`, which requires Project-policy view
permission and returns the local version, complete definition and resolved
effective policy from one lineage snapshot, with `Cache-Control: no-store`.
A replayed publication receipt is not used as evidence of current capacity.

The output requirements still come from the same Coder settings, including the
ordinary worker's individual-output ceiling. When capacity is insufficient,
startup raises only fields that still equal their last managed values. It copies
the current definition, preserving unrelated edits such as concurrency and any
manually changed output limits. A sufficient manual ceiling is accepted without
publication; an insufficient manual ceiling is rejected with the field,
required value and actual value. A changed inheritance boundary requires manual
review before automatic widening. The updater never adopts an unrelated manual
output value merely because it appeared in another successful policy update.

`agent-validation/output-policy.json` retains the exact pending publication,
its base version and the output fields the stand owns. Keep this private file
with the stand state. It is written atomically before publication under the
existing lifecycle lock. If the response is lost, startup can replay that exact
request to recover ownership. Before replacing the retained request with a later
increase, startup settles it through its original idempotency key even when the
current version still equals its base: the original request may still be running
on the server. An unresolved transport error preserves that request for the next
restart. After settlement, startup rereads the current effective policy, including
any intervening manual changes, before calculating the next increase.
Successive managed increases use the current version as their precondition; identical
restarts publish no new version. A concurrent edit is fenced and reported;
restarting preparation rereads current state rather than retrying without a
version check. A missing ownership record never grants authority over a changed
manual value.

This reconciliation runs even when the catalog needs no changes. Existing
profiles, Flow and Configuration publications need no dependency update for
this ordinary-policy repair.

Adopting the byte-budget model in a previously published Flow is a distinct,
one-time dependency change: rebuild the stand, review **Update pipeline
dependencies**, publish the Flow and its Configuration, then start a new Run.
Old Run/profile pins are not widened in place. The generated host Agent's old
32-file maximum is recognized only as an exact previous generated configuration
during an atomic installation update; unknown manual edits still fail before
stopping the current installation. No manual count adjustment is required for
the standard migration.

An already stopped Run retains its original binding; cancel it before starting
a new Run after updating the stand.

Startup detects stale budgets, resource declarations and smaller actual Build limits.
It installs an additive Coder generation and preserves old Profile and Run pins;
repeated startup reuses the same generation. A compatible image rebuild does
not introduce another logical profile. Because the permission request changes,
existing Flows need an explicit **Update pipeline dependencies** review: select
the compatible Coder profile, publish the Flow, then publish its Configuration
with the current Delivery access profile and reviewed budget. Manually narrowed
Project permissions are not widened automatically. An already accepted Run
keeps its original limits; cancel a stopped Run before starting a new one.
The same explicit adoption applies to the new Coder token ceiling: raising the
installation default does not rewrite the published Flow's node budgets or its
Configuration admission budget. Review their updated budgets before publishing.

UI baseline and candidate checks use `ui_verification_process_count` in
`deployment/local-stand/factory-delivery.json` (256). Linux counts threads as
processes for this limit: a browser, Playwright and a web server can exhaust the
64-process ceiling inherited from triage even while memory remains available.
The UI preset derives its descendant ceiling from the same value and propagates
both ceilings into the native verifier, Agent policy and installed Delivery
access declaration. Ordinary checks keep their original process limits; core
Factory execution still enforces each accepted Job's exact permissions.

Startup detects UI commands with an older process ceiling even when their
scripts are unchanged. Readiness checks memory, disk, time and artifact/report
counts and byte budgets on the exact Build Configuration. Each immutable Build
version is read once per readiness pass. Ordinary verifier readiness requires
the Build to cover the full elapsed grant signed into the Job. Installation
rounds that grant up to whole seconds and preserves a longer template timeout.
The command itself spends at most 60 seconds and half the installed elapsed
grant on ordinary checks. The UI verifier uses `ui_verification_timeout_millis`.
New verifier commands also reserve ten percent of the effective execution
window for reporting and cleanup. The earlier deadline and any narrower
manual time limit still apply. If the Agent omits deadline metadata, the
verifier uses the frozen Flow deadline and authorized time. Older Agents omit
it, and Windows omits it because rooted reads of protected files are
unsupported. Repeated updates reuse compatible bindings. Published Flow limits,
admitted Runs and their exact verifier bindings keep their original settings.
After updating the stand, review the new UI commands through **Update
pipeline dependencies** and publish the Flow and Configuration. If the launcher
reported a shortfall in a retained **Delivery** access profile, review and
publish its replacement before selecting it for the Configuration. An existing
blocked Run cannot acquire larger permissions by retrying it.

Standard baseline and candidate verifier generations include their exact test
author profile pin as well as the test policy. Changing the author budget or
instructions can select a new producer while leaving the verification worker,
test files and verification command unchanged. Startup installs a separate
verifier binding for that producer and retains the previous binding unchanged
for admitted Runs. The logical command identity stays the same; repeating the
installation reuses the same new binding, including both standard and UI checks.
An interrupted upgrade can therefore be retried with the original stand command;
removing the retained catalog or resetting stand data is unnecessary.

When author and analysis budgets differ, the same Tester role has two clearly
named seeded profiles: **Tester · Delivery (test author)** and
**Tester · Delivery (verification)**. Select the former for protected-test
generation and the latter for optional verification analysis. Equal budgets
can still use the shared profile. Installation is additive and does not rewrite
published operator profiles or admitted Runs. Adopt changed budgets through
the dependency preview, Flow validation/publication and the Configuration's
new root Flow selection; ordinary permission checks remain mandatory.

Tester may preflight a fresh copy with:

```sh
node /opt/octacity/ui-verification/prepare.mjs prepare \
  /opt/octacity/ui-verification /workspace/source /workspace/scratch/ui-preflight
PLAYWRIGHT_BROWSERS_PATH=/opt/octacity/ui-verification/browsers \
  node /workspace/scratch/ui-preflight/ui/path-to-check.mjs
```

The second command is illustrative: select the actual check, do not create a
placeholder script. The runner supplies the browser path automatically during
protected verification. Keep test files, reports and caches under
`/workspace/scratch`. When using Vite, select an explicit scratch `cacheDir` and
`configLoader: "runner"`, or a self-contained configuration with `configFile: false`:
the default config bundler and dependency cache write under `node_modules`.
This environment supports the repository's UI checks;
it is not a package resolver for arbitrary repositories or changed lockfiles.

The agent selects the test language, framework, working directory and module
format from the target project's manifests, build configuration and existing
tests. Factory does not choose them for a step. The installed verifier does not
create an ESM package or provide a global `require`. For temporary Node tests
outside a project package, declare the format explicitly (`.cjs`/`.cts` or
`.mjs`/`.mts`). ESM scripts needing `require` or `require.resolve` must declare it
with `createRequire(import.meta.url)` from `node:module`. Select the test child's
working directory from the project's configuration and fixture requirements;
keep test files, reports and caches in scratch.

The stand's selected generated-test author/verifier pair uses a two-phase shell
contract. Before submitting test bytes, the author must run its complete script
with `OCTACITY_TEST_PHASE=preflight` against the prepared source and correct
loading errors within its budget. The current Delivery guest permits loopback
listeners. Retained guests with a stricter policy can return `listen EPERM`.
When a listener is denied, use a project-supported offline loading mode, such
as Vite middleware with HMR disabled. Finish authoring after successful loading.
The independent verifier owns baseline and acceptance assertions, including any
browser/server execution they require. This execution guidance is
added by the compiler for protected authors, including retained profiles; it
does not change their semantic contract or require republishing a Flow or
Configuration. When observing an already accepted Build, the server selects the
exact wording by the prompt digest and size in the retained Job manifest.
New Builds use the current guidance. The observer still checks every generated
document and the Codex provenance against the accepted invocation.

The script chooses a project-native
collection, loading or compilation command without executing acceptance
assertions. It confirms successful loading with exit 0 and the exact final stdout
line `octacity:preflight:ready`; setup errors use exit 2. The isolated verifier
independently runs that same preflight before invoking the immutable script with
`OCTACITY_TEST_PHASE=verify` for the actual assertions. Both invocations share
the existing deadline, selected source, installed dependencies and access
restrictions. Each phase receives a fresh private temporary workspace; in the
isolated executor it is mounted at `/workspace/scratch`, while the source remains
read-only. Files, caches and dependency symlinks created during preflight are not
carried into verification. The complete script must prepare its temporary files
in each invocation; it can use the same fixed scratch paths without collisions.
Preflight must also self-check the script's result adapter with synthetic pass,
assertion-failure and setup-failure results using the selected framework's actual
error representation. Loading alone cannot verify result classification. These
self-checks do not execute product assertions or require a development server.
Prefer structured assertion results. If a Node reporter uses explicit
`acceptance:<line>` markers at assertion sites, the installed author instructions
include a tested reference adapter: it recognizes a bare marker or an `Error: `
prefix on the first diagnostic line, including ANSI color and LF/CRLF formatting.
Comparing the complete formatted error message with a bare marker incorrectly
turns an assertion failure into an unavailable environment. Unknown errors, global
runner errors, missing results and mixed assertion/setup failures must remain
inconclusive; never classify every failed test as an acceptance failure. Only the
existing bounded numeric feedback can be shared with the developer. The project
still chooses its framework and result adapter; this reference adds no runtime
dependency or mandatory test tool.

Restarting the updated stand installs the current standard test-author
instructions even when its environment and budgets have not changed. For a saved
pipeline, review its dependency update and adopt the updated Tester preparation
profile; role instructions are pinned settings, not an environment-only upgrade.
Installed compiler instructions use the native `FactoryText` contract: at most
4096 UTF-8 bytes of trimmed text without control characters (including newlines),
independently of the larger limit for role-owned instruction
artifacts. The Delivery installation regression test checks every generated
compiler's instructions against this contract. Keep the standard guidance concise
and code examples inline; an overlong or multiline instruction rejects the entire
catalog during packaged preflight.
Accepted Builds and retained test artifacts remain immutable: an old script with
a broken reporter is not repaired by rerunning that same artifact. Start a new
Delivery Run to regenerate checks after updating the stand; do not edit protected
test artifacts by hand.

The executor removes each phase workspace on success, failure or timeout. A failed
or unconfirmed preflight cannot count as a failed product assertion or supply
developer feedback. Only
the existing bounded environment-failure code is retained; private stdout,
stderr and protected test source are not passed to the developer. This gate
does not itself add a Flow transition back to the test author.

This protocol belongs to the explicitly installed verification capability, not
the Factory engine or other steps. Imported test packs retain their own protocol
and package configuration. Earlier published verifiers retain their original
behavior; adopting this changed author/verifier contract requires the explicit
pipeline dependency update and publication. New Runs then use that published
selection; already admitted Runs keep their frozen dependencies.

The post-review verifier's **Verification analysis** selects **Without AI
analysis** or a separate **Tester · Delivery (verification)** step. Factory
always starts the ordinary verification Build, including when Tester never
calls a tool. An attached Tester runs after its retained result and receives
only the bounded verdict and safe summary through `verify_candidate` with
`action: status`. It cannot replace the candidate, inspect private test bodies,
or turn a failed, missing or indeterminate check into a pass. The downstream
validation gate must consume the runner's verified result, not the AI summary.
Connect both steps to the same predecessor outcome using a parallel-start node;
Factory orders the verifier before its bound Tester. One active Flow node slot
is sufficient. The stand retains a separate one-slot validation Agent and pool;
each Agent has its own Microsandbox image installation. Additional AI analysis
does not replace the mandatory frozen checks or their verdict.

Before starting either stopped Agent (primary or validation), the launcher checks
its saved registration against the management API. When the server confirms that the
registration expired, the Agent is enabled and idle, and its name and Pool match
the expected standard local Pool or retained validation-worker receipt, the
launcher installs a fresh enrollment for that same Pool and version.
The credential replacement is atomic and owner-only;
the Agent exchanges the enrollment for a new registration on startup. A valid
registration or an already running worker is retained. Missing registration
evidence, a revoked registration, a different Pool, or a disabled or busy Agent
requires operator inspection in Console and does not trigger automatic enrollment.
An API failure preserves the saved credential and reports a registration-check
error before worker launch. This Agent registration is
separate from the Codex model session; no model login, Flow edit or data reset is
needed to renew an expired validation Agent registration.

The Delivery guest includes the checksum-pinned Bubblewrap companion from the
selected Codex release. Shell execution keeps Codex sandboxing enabled. A new
guest recipe is installed beside earlier image archives. Updating an existing
stand adds profiles with a short installation suffix when their Build binding
changes; existing profiles and published Flows keep their original bindings.
Select the new profile and matching verification commands, then publish a new
Flow version to use the updated guest.

The UI toolchain reads `inputs.json`, its repository version checks, the list of
retained Octa versions and the Docker context from one Git revision. The cache
key covers the pinned build inputs and the committed files admitted by the
Docker context policy. Local edits to those inputs take effect after a commit.
Documentation-only commits reuse the image.
Guest recipes use a stable local tag derived from the inspected image content
ID rather than the source-cache tag, so identical toolchains reuse the retained guest archive. This reuse does
not change an earlier published Build or Flow's immutable dependencies.

The installation adds a content-pinned Delivery access ceiling covering the
installed runtimes, verification commands and explicitly installed publisher.
The default `tools/factory-stand` setup publishes **Triage** and **Delivery**
access profiles and keeps the shared **Standard** launch policy. On an older
stand, the original unmodified Standard access profile is renamed through a
new Triage version with the same permissions. Its default selection advances
only if it still selects the original version. Operator-selected defaults and
existing Configuration and Run pins are retained.

Select **Delivery** with **Standard** when publishing a Delivery Configuration.
Repeated startup reuses matching profiles, including an equivalent manually
created Delivery profile. Installed Delivery changes can publish a new version
of the installer-owned profile; a conflicting operator-owned profile requires
explicit review. Each step still selects its own inputs and access within that
ceiling. The bundled triage example independently selects MCP evidence
verification for its eligibility result; classification consumes that accepted
handoff using its ordinary classification result contract. Applying that result
to the Issue is a separately configured local action, not an implied side effect.

On restart, the installed `config/server/factory-profiles.json` uses the Server's
4 MiB catalog limit; small bootstrap receipts keep their separate 128 KiB limit.
When a Delivery update would exceed the catalog limit, the installer stores
byte-identical verifier programs once and references them from their original
profiles. The Server resolves those references before qualifying each verifier.
Build, tool, input and report bindings retain their exact versions and digests.
Retained installation evidence keeps the original unshared form. If the catalog
still exceeds its bound, staging reports its size and stops before replacing the
installed configuration.

An older launcher may incorrectly report `Factory fixture receipt has an invalid
size` for a valid profile catalog larger than 128 KiB after adding Delivery
bindings. Update the launcher code and rerun the same command with the existing
root and installation arguments. Do not truncate the catalog or reset the stand:
profile history and published pipeline pins remain part of the installation.

#### Build both pipelines entirely through UI

On a clean stand, `tools/factory-stand` publishes the manual Triage and
Delivery examples when you supply approved Delivery write directories, the
target branch and its private publication token. Installation publishes the
definitions and Russian Project documents without starting a Run. The GitHub
Source for Triage remains disabled. See the [Russian installation and verification steps](triage-and-delivery-ui.ru.md).

The ordinary stand installs the local classification capability, **Triage** and
**Delivery** access profiles and the shared **Standard** launch policy. Updating
with the original root/installation arguments preserves published pipelines and
operator data. Classification application remains an explicit Flow setting.

The installer records its Project `Delivery` access profile publication before
sending it. A replay of
that exact request proves ownership of the current profile version, including
after a lost response. If an unaccepted request is rejected during permission
validation or version checking, the current publication stays in place. Older
profiles without publication evidence and operator publications keep their own
versions, including when their permissions match an old installer value. When
such a retained profile differs from the installed ceiling, the launcher prints
its version and any known limit shortfalls with the required and available
values. Open **Project → Factory settings → Access profiles** and publish a
reviewed version if the selected Flow needs additional authority. Existing
Configurations keep their pinned access profile versions.

The stand also seeds **Правила классификации Issue** from
`deployment/local-stand/issue-classification-rules.ru.md`; its title and asset path
are configured in `factory-triage.json`. It explains the eight default selected
fields without defining a second schema. Initial setup includes it in the seeded
Flow's Project context. Restart adds it only if absent, scans all document pages,
and preserves an existing available document with that title, including operator
revisions. After its input retention expires (30 days), restart creates a new
publication from the bundled guidance with its own retention deadline. A new
publication uses a new idempotency key; HTTP retries of that publication retain
the same key and bytes, including recovery from a lost response after commit.
Existing published Flows and their document pins are unchanged; select guidance
explicitly when authoring a new Flow through the Console.

For a fresh installation whose Factory catalog must start empty, add
`--no-example-pipeline` to `tools/factory-stand` and the usual source/Delivery
arguments. This installs technical workers, Runtime, reusable agents/Profiles,
Project documents and policies without creating a Factory Flow, Configuration or
Source input. Restart retains this mode even when the flag is omitted. It does
not delete an existing example; use a fresh disposable root for this qualification.
The ordinary CI worker Pipeline is a technical executor and remains installed.

Use the [UI authoring walkthrough](factory-pipeline-authoring.md#author-ticket-delivery)
to create triage with Project-backed result fields and explicit local application,
then independently create Delivery v2 with reviewed snapshot admission mappings.
Administer ordered **Sizes** in Project **Issue field settings**, then select
**Create specifications starting at size** in the Delivery example. This is
reviewed Flow policy; it adds no installer flag or ambient size routing. Publish
each Flow and its own Configuration. Delivery reads the effective Issue
snapshot and asks for no producing Run.

#### Qualify Issue-snapshot delivery

Use an isolated stand and an explicitly reviewed test repository/publication
target. Updating an existing stand reuses its root and matching installation
arguments; it does not require a reset. The launcher installs runtime/profile
capabilities, not a completed Issue-snapshot delivery Flow or permission to
activate intake. **Triage** / **Delivery** access profiles remain distinct, with
the shared **Standard** launch policy; each step requests its own narrower scope.

1. In Project **Issue field settings**, publish the intended component and
   priority/type choices and supported custom fields. Retain stable IDs and the
   catalog version. Configure **Sizes** in increasing order (initially
   `small`, `medium`, `large`) and review the Delivery specification threshold. For the complete
   `ticket-delivery/v9` example, also publish its required semantic fields from
   the [resolver prerequisites](../../config/factory/presets/ticket-delivery/README.md#issue-snapshot-example).
2. Prepare requirements/acceptance and classification in Issue **Properties**,
   or explicitly configure
   [Apply classification to Issue](factory.md#explicit-local-issue-classification-actions)
   on triage's accepted result. The ordinary installer supplies the guarded local
   writer under its management principal and its explicit permission in the
   installer-owned Triage access profile. Rerun the installer with the same root
   to upgrade the catalog; a customized access profile remains subject to review.
   Installation alone enables no classification effect.
   Confirm applied values, exact origin and freshness on the Issue.
3. Publish an independent consumer with an Issue snapshot, reviewed admission
   mapping, required/optional fields and explicit per-step projections. Use the
   [operator walkthrough](factory-pipeline-authoring.md#author-ticket-delivery)
   and [headless sequence](../reference/issues.md#headless-issue-snapshot-sequence).
   The generic editor includes admission controls; **Start from an example →
   Ticket delivery · OctaCity (v9)** collects the same selections and opens an editable Flow. Keep automatic Source input and
   Reporter effects disabled for this manual trial.
4. In **Documents**, create an Issue-owned publication and a new immutable
   version. Verify they are absent from Project documents/step selectors and
   unreadable through another Issue. Separately link an exact shared Project
   publication, then post a comment/reply in **Activity**. Publication and append
   must leave the material selection and execution history unchanged. Explicitly
   review/select the intended document versions and comment as Issue materials.
5. To qualify text consumption, the consumer must declare those materials with
   count/UTF-8 bounds and recipient steps; the default `v2` consumes no text.
   Review exact owner/publication/digest, values, omissions and body availability.
   Start with the reviewed Issue version/digest and no triage Run selector.
   Confirm only declared steps receive that frozen subset. An unavailable
   required body must block admission; an optional omission must be explicit.
6. Publish newer text, append an unselected comment and edit the Issue after
   admission. Inspect the original execution in **Runs**, then restart and retry
   its original request. Its snapshot, digests, Work/Run and selected bytes must
   remain unchanged; sibling stages must receive no undeclared text. A stale
   classification before a new admission must require fresh review/reassessment.
7. Reuse the exact delivery Configuration for an independently manually prepared
   Issue and one classified by another triage Flow. Retain the original protected
   test handoff, candidate review, mandatory validation and confirmed test PR
   checks. Separately verify that a newly published exact producer-result
   consumer still accepts its selected upstream result under its own contract.

Record revision/component/image/CLI identities, Configuration and Issue versions,
safe provenance, request/snapshot digests, ordinary Build results, publication
receipt and negative-case diagnostics. UI visibility alone is not execution
evidence. The packaged classification/manual/replacement journeys were observed
in [tasks 7.1–7.2](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-7.1-7.2-review-fixes.md);
broader regressions are in [7.3](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-7.3.md).
The packaged document/comment journey and a fresh exact producer-result control
passed in [task 7.5](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-7.5.md).
Run the [packaged material qualification](../testing/backend-contracts.md#packaged-issue-material-snapshots)
to reproduce its Console, native Job, owner-isolation and restart checks.
Do not enable real provider effects merely to reproduce a documentation check. For an upgrade or rollback,
follow [the version/retention procedure](../reference/factory-pipeline-authoring-migration.md#issue-snapshot-cutover-and-spec-order).

To add reviewed checks, open **Additional verification** on the Tester
step. Upload files or a folder, or select a Project repository and give an
exact revision and the relative paths to read. Select the shell scripts to
run and/or the Octafile and task names, then **Freeze verification inputs**.
Files without an entrypoint are fixtures. Factory pins the uploaded or
fetched bytes and keeps them private alongside the generated suite. The
original private publication expires after 30 days. The editor shows its
deadline when you freeze the selection. Replace an expired selection and
publish a new Flow version before starting a new run. Publication, readiness
and admission require the selection to cover the configured execution window.
Use installed baseline and candidate commands that support these inputs.
The commands with `-isolated-v2-` run each check under the standard non-root
Factory user. A user namespace lets the verifier set up private process and
mount namespaces with separate scratch, temporary files and shared-memory files.
Checks cannot write to the report directory, and their background processes end
before the verifier writes its reports. If isolation cannot be set up,
verification is inconclusive. Published Flow versions keep their exact command
bindings. On an existing stand, update the stand, select the commands with
`-isolated-v2-` and publish a new Flow version.

An Octafile include must name an explicitly selected file relative to the
including Octafile. Use its exact, case-sensitive task name, such as
`Checks:_Verify`. Only literal task names up to 128 UTF-8 bytes are accepted.
Select regular files when freezing from Git. Absolute include paths, path
templates and monorepo discovery are rejected. A baseline confirms the defect
when the generated checks observe an assertion failure. If the generated
checks pass and a supplementary assertion
fails, preparation pauses for input. A supplementary failure also rejects the
reviewed candidate.

Shell scripts receive the source directory as argument 1 and the fixture
root in `OCTACITY_TESTS_ROOT`. For a Tester-authored script, emit the final
stdout line `octacity:assertion:failed` and exit 1 only after an assertion
actually fails. Exit 0 for a pass and use another code for setup failures.
New standard commands require safe feedback before that final marker:

```text
octacity:assertion: {"acceptance_line":2,"comparison":"equal","expected":1,"actual":0}
octacity:assertion:failed
```

Whitespace between `octacity:assertion:` and its JSON object is optional.
Both forms use the same closed numeric validation; neither admits test text,
stack traces, paths or arbitrary messages.
Reports accept LF or CRLF line endings and trailing spaces or tabs after the
final `octacity:assertion:failed` marker. The marker is normalized the same way
for the exit verdict and numeric-feedback parsing, so formatting cannot discard
an otherwise valid failed assertion. Arbitrary text after the marker is invalid.

`acceptance_line` is a one-based line of the original public Work acceptance
document (1–65535). Comparisons are `equal`, `greater` and `less_or_equal`, with
actual on the left and expected on the right. Both values are signed safe JSON
integers. For fractional measurements, prefer Boolean 1/0 computed from the
original predicate (`comparison: equal`, `expected: 1`, `actual: 0` for a failure).
Alternatively multiply both operands by the same positive scale only when the
results are safe integers and the original comparison's truth value is unchanged.
Do not round the operands independently: failed `20.4 <= 20.2` would become true
as `20 <= 20`. Scale 10 instead retains the failure as `204 <= 202`; when no safe
scale is guaranteed, use the original Boolean predicate. At most
32 failed observations per class survive. Unknown fields, strings, satisfied
comparisons or missing usable feedback cannot establish an implementation defect.
No test names, source, expressions, paths, messages or stacks enter this protocol.
The candidate report retains this data on failed classes; the classifier receives
the public acceptance artifact and rework forwards the class results as
`validation_feedback` alongside remediation. Baseline coverage keeps its original
class/outcome-only shape.

Observation contracts pin `report_version`: an absent field is the historical
`v1` (four preparation reasons), serialized without adding a field or changing
the old task digest. New installations select `v2` (ten finite reasons). Both
vocabularies are frozen independently of the server's current enum. Offline
catalog qualification and accepted Build observation therefore preserve a valid
v1 compiler; genuinely unsupported schemas are still rejected. Replacing the
published Flow cannot rewrite an already accepted Run. Adopt the new Flow data
bindings explicitly to enable structured feedback in a pre-existing graph.
Operator-supplied shell checks use exit 1 for a completed failed assertion.
Octafile tasks get the source and fixture paths as `OCTACITY_TEST_SOURCE` and
`OCTACITY_TESTS_ROOT`. A skipped task or a runner failure leaves verification
inconclusive.

To run the native verifier regression, set `OCTACITY_DELIVERY_TEST_NATIVE` to
the installed native bundle and `OCTACITY_DELIVERY_TEST_IMAGE` to the retained
Delivery image reference. Use the stand's `MSB_HOME`, `MSB_AGENTD_PATH` and
`MSB_LIBKRUNFW_PATH` when running
`python3 -m unittest discover -s tools/tests -p test_factory_delivery_setup.py`.

The stand also supports the older workflow with a reviewed, ticket-specific
pack. In a private directory outside the repository, save a reviewed `checks.sh`
and a `pack.json` that identifies an Issue with acceptance criteria by UUID.

```json
{"name":"issue-23","issue_id":"00000000-0000-0000-0000-000000000023","script":"checks.sh"}
```

```shell
chmod 0600 /absolute/private/issue-23/{pack.json,checks.sh}
tools/factory-stand --root /absolute/private/triage-stand \
  --delivery-test-pack /absolute/private/issue-23/pack.json
```

The launcher pins the exact title, description, acceptance criteria, and script.
Repeat `--delivery-test-pack` for additional Issues. If the Issue or script
changes, rerun the command and select the newly installed versions when updating
the Flow. A published Flow stays pinned to its previous pack contracts while the
matching Builds and plugins remain installed. The installed Coder scope is
retained when subsequent invocations omit it.

Use **AI-агент → Команда** (English **AI agent → Command**) for the protected
test author and select `delivery-author-issue-23-…`. Attach the Work task and
its original acceptance artifact as explicit task Context. In advanced bindings,
the acceptance artifact comes from the admitted Work at `/artifacts/acceptance`.
Keep that step source-free. For the baseline and
candidate steps select `delivery-baseline-issue-23-…` and
`delivery-candidate-issue-23-…` under **Build command**. Select commands from the
same pack revision and connect the accepted protected inventory explicitly.
The baseline uses the selected base revision and the candidate check uses the
selected retained candidate. The optional reproduction command checks the base
against the original Issue.

The reviewed script runs under `/bin/sh` with the source directory as `$1`,
read-only source, and no credentials or network. Return `0` when the checks pass,
`1` for a confirmed test failure, and `2` for missing dependencies or other
setup errors. Keep prerequisites within the guest and verify them explicitly.
The candidate cannot replace the protected script. Both checks run the same bytes.

To also install the trusted draft-PR action, add `--delivery-target-branch`
with an explicit base branch and `--delivery-token-file` with a separate
owner-only GitHub credential. Select that action separately in the Flow when
publication is desired.

Subscription mode records tokens/time and reports monetary cost as unknown
unless the native client provides it. API mode requires reported cost or
explicit operator pricing. Finite technical budgets remain in force in both
modes; unknown cost is never converted to zero. Reviewed model, network,
resource and budget defaults are in `deployment/local-stand/factory-triage.json`.
The output budget covers Artifacts and Reports together: the default reserves
32 MiB for trace/provenance Artifacts and 32 MiB for Reports per model step.
Ordinary Job output ceilings are narrowed to that step's exact permissions;
unused capacity from a broader Build Configuration is not reserved again.
Protected-input downloads use the same operator-configured additional CA roots
as coordinator requests and output uploads. Certificate and origin checks remain
enabled; the local CA does not need to be added to the workstation trust store
for the Agent to download a step's context.

The investigation MCP token is a separate private credential, scoped to this
Project's Issue search/read operations, with a 30-day expiry. It is distinct
from the AI login and server Reporter credentials. The authenticated gateway
listener is HTTPS on loopback port 8444, with only `/mcp/issues` exposed.
`OCTACITY_LOCAL_STAND_MCP_PORT` changes that host port before installation.
The isolated guest uses the stand's public CA through its standard trust store;
no private key or credential enters an image. Only the eligibility stage
receives the reviewed investigation connection. The analyst receives its
explicit selected Context and accepted predecessor results through Server.

Open the Console at `https://octacity.localhost:8443` after installing the
public stand CA as described below. In the Project's Factory page, use
**Inspect Flow Definition → Edit Flow draft**. Each reasoning step separates
**Executor**, **Step task**, **Documents** and **Tools and access**. Change the
fit/duplicate or classification assignment in **Step task**, not in the reusable
agent. Pipeline completion criteria use the common process editor and explicitly
select both reasoning steps. Editing publishes a new immutable Flow version;
select it explicitly in the reviewed Configuration.

The optional example uses the common template resolver, then applies
`flow_limits` from `deployment/local-stand/factory-triage.json` before normal
validation/publication. Structural ceilings (depth, expanded nodes, repeats,
fan-out and WIP) stay under that reviewed stand policy; the selected execution
policy supplies the exact budget and permissions. Resolver product defaults do
not replace those settings. Retained installations keep their original versions.

Create, view and edit shared documents in **Project documents** in Project
settings. The initial Project goals and process criteria are exact managed
Artifact publications. Document edits create new identities; attach the intended
version explicitly to each step. Existing accepted inputs and Runs retain their
original bytes. The default creates no triage-rules document and requires no
fixed rules slot. Independently selected controlling policy keeps its ordinary
precedence and cannot grant permissions.

Project Context is an optional template input: discovery marks each
`/context/{alias}` as optional, and resolution can omit the Context map. Selecting
documents remains explicit; omission does not create placeholders or relax the
ordinary Role/Profile requirements.

Repeated startup resumes the retained installation. It neither reseeds published
agents/definitions nor renews credentials or expired documents. New example
publications use separate `manual-v1` identities and replay keys; historical
specialized Role/Profile versions and saved triage remain unchanged. An existing
stand with a completed receipt continues its original configuration; changing
it uses explicit ordinary versioned editing, not a reset or an automatic rewrite.
An incomplete installation with a repository-backed worker is rejected before
publishing the new no-code Flow; use a separate empty stand root for the example
or review a compatible worker/profile through the common management controls.
Project documents and the MCP token expire after 30 days: renew credentials
through the existing private installation updater, publish fresh documents and
review their selection before admitting new work.

Before enabling intake, inspect the exact Configuration readiness and preview
in Console. Resolve every blocked/unknown dependency, confirm separate stage
profiles and Context, and keep Issue import independently disabled unless
wanted. Initial Source selection is open/unlabeled tasks. Explicitly update
the connection's label scope before configuring finite Reporter effects;
the default installation does not infer writes from model output or create
labels. Confirm the reviewed effect mapping and Reporter grants, then enable
the Configuration and Source input through their ordinary versioned editors.
Triage process completion means accepted assessment/classification; it does
not claim implementation, passing CI, a delivered fix or a closed Issue.

Results and local workflow status belong to their existing Server owners;
Reporter delivery is a separate ordered receipt and can remain pending or
forbidden after a decision is accepted. Retry/recovery must use those owners,
not rerun a model or replay a provider write from the launcher. Read the two
assessments, evidence/unresolved reproduction and delivery diagnostics on the
Run. A real paid-model/GitHub-write pilot requires separate authorization.

Stop and resume using the same private root:

```shell
tools/local-stand down --root /absolute/private/triage-stand
tools/factory-stand --root /absolute/private/triage-stand
```

Resume reuses connection/resource/profile/document references and preserves
operator changes. An omitted `--source-repository` reuses the saved code source;
the public default applies only to a first installation. An explicitly different
source is rejected. After a successful installation update, resume uses the
effective private catalog, Agent policy and installed connector/credential inputs,
rather than replaying their original seed files. It does not renew credentials
or undo revocation. When committed sources select a new native Agent installation,
ordinary resume preflights and atomically rebinds the generated configuration to
that installation, retaining the installed catalog and policy. Failed startup
restores the previous configuration; no reset or volume deletion is needed.

##### Upgrade a retained Factory stand

Use the same stop and resume commands above with the same private root and
named volumes. Stand builds use the committed revision. Before upgrading,
retain matching backups of PostgreSQL, the object store and the private root.
Keep the installed capability catalog available with its exact declarations.

On startup the default Factory launcher uses the reviewed installed ceiling to
provision [Project Factory policies](factory.md#project-launch-policies-and-access-profiles)
and imports the retained triage Configuration's exact legacy bindings. The
original Configuration version and digest, existing Work and Runs, and
operator-selected defaults are preserved. A clean installation starts with
its Project defaults selected and admission disabled for review.

For other retained Configurations in the same installation, have a Project
administrator provision the exact original launch and access references through
the same management command. If an access declaration cannot be recovered, new
admission reports an unresolved binding. Recover the exact declaration and retry
provisioning with a new idempotency key, or review and publish a Configuration
replacement using verified Project policies. Reuse the original key when the
previous response was lost. The default launcher checks unresolved references
again on resume and opens a new provisioning operation for those still missing.
Keep the original Configuration version for historical inspection.
An enabled Source waiting for a legacy mapping can scan again after import
without using up provider retry attempts.

New stand catalogs pin the generated ceiling by the digest of its permission
declarations. When updating an existing catalog, keep the grants for a retained
exact ceiling reference intact. Publish changed grants under a new reference.
For a new Configuration, the launcher reads the current Project defaults after
provisioning.

Changing catalog or policy still requires an explicit installation update.
Use a separate clean root for an unrelated Factory installation.
For binary rollback, stop new admissions and restore compatible application
and data together from matching backups using the upstream updater. An older
binary cannot interpret Configuration versions published with Project policy
bindings. Confirmed reset below is only for deliberately disposable data.

##### Other installation options

Additional external MCP servers are optional. Configure them through the
selected AI plugin's supported Runtime editor/private installation with exact
executable/transport/configuration pins and separate per-connection secret
references. Qualify the ready-made server's native platform, auth, allowed
resource scope, read-only tool list, capture and denied-write behavior before
deployment. Mere presence in a model's home or a successful health check does
not qualify it. Missing upstream support blocks readiness; do not introduce
an implicit credential or transport fallback.

Ordinary `tools/local-stand up` keeps Factory disabled without an installed
catalog. To opt in manually, supply an operator
owned native profile catalog with mode `0600`:

```shell
chmod 0600 /absolute/private/path/factory-profiles.json
tools/local-stand up --factory-profiles /absolute/private/path/factory-profiles.json
```

The launcher copies the bounded catalog into its private server bundle and
enables bounded Factory workers. It applies the Factory Compose overlay only
for that installed bundle. `down`, `status`, `logs`, and `reset` detect the same
installation without a second flag. Repeat `--factory-profiles` on subsequent
`up` commands; the bundle is immutable and rejects changed contents. Changing
the installation requires a deliberate reset of the disposable stand state.

The native Agent requires its own independent policy; a server catalog does
not enable Agent authority. Supply it separately:

```shell
tools/local-stand up \
  --factory-profiles /absolute/private/path/factory-profiles.json \
  --factory-agent-profile /absolute/private/path/factory-agent-profile.toml
```

The Agent policy is an owner-only regular TOML file with `version = 1`,
`factory_permissions`, `tool_executables`, and `allowed_network_hosts`, plus
optional `change_set_capture`, `factory_credential_profiles`, and
`protected_reader`, using the existing Agent configuration types.

An explicitly installed stdio MCP program can set `standalone = true` in its
existing `tool_executables` entry, alongside `path`, `version`, `platform` and
`sha256`. Omission retains the installed plugin compatibility contract. Standalone
mode verifies a native binary for the runner's guest platform, trusted ownership,
exact file digest and pre-execution byte revalidation; it cannot replace the
plugin-owned Codex executable. A shell script alone does not qualify its guest
interpreter. For a script-based server, install and qualify the native interpreter
and retain reviewed script/supporting bytes through the existing input mechanisms.

Inventory is separate from workload authority: explicit command/executable,
network and resource grants are still required. The server Runtime's
`settings_support.mcp_executables` and the selected MCP command must name the
verified guest projection, not the host path. Microsandbox exposes inventoried
programs read-only under `/opt/octacity/tools/tool-N`; the mapping belongs to the
exact installed tool set and must be requalified when that installation changes.
Dependencies such as shared libraries still belong to the qualified guest image.

Permission references and tool entries must agree on exact executable identity, version and SHA-256. Tool
paths are absolute and verified before use. The file supplies credential
aliases through `factory_permissions.secret_profiles`. Install private JSON
credential values separately and map only their absolute paths through
`factory_credential_profiles`, as described in [Agent operations](agent.md).
The launcher preserves these references in the Agent policy and never copies
the values into the server catalog, generated configuration, or receipt.
The Agent validates the private files before enabled execution; installing a
reference does not grant a Job permission to consume it. Changing a reference
after publication requires reset. Rotate values in the separately owned file
and restart the Agent without changing its reference or exposing it to the
server.

`protected_reader` selects a separate released reader distribution, its exact
tool/executable identities, platform, and resource/output bounds. It does not
add the reader to model plugin tools. Keep its distribution outside all Agent
writable roots, source-plugin/Octa installations and credential directories.
The installed Agent validates the technical envelope and binary inventory in
preflight and startup; backend capability matching still rejects an
unqualified reader or requested permission. Changing that policy also
requires reset. Omitting both fields preserves the ordinary stand profile.

For a separately released Linux ARM64 reader, native staging accepts
`tools/stage_local_stand_native.py install --protected-reader-root DIR`
(or `all` with the same option). Keep the usual staging arguments for the
pinned inputs. `DIR` must contain exactly the released worker `manifest.json`
and `octacity-protected-reader`. Staging checks the platform, digest, file
bounds, ownership and absence of links, adds the files to the installation
inventory, and records their relative root under `protected_reader` in
`installation-manifest.json`. Use that root below the printed installation
path in the Agent policy. The installation name includes the reader digest;
an ordinary installation without the option keeps its original identity.
Staging does not qualify the reader backend or execute the worker.

`change_set_capture` selects the existing Agent capture provider and its own
operator-pinned executable; it does not infer capture authority from model
outputs or the server catalog. The current provider is `git`. Its `executable`
contains an absolute `path`, `version`, `platform`, and `sha256`, with the same
byte verification as independently installed tools. The Agent validator also
requires a distinct canonical path outside Agent-owned writable roots. Omitting
this field keeps capture unconfigured. Changing or removing it after publication
requires reset, just like changing the remaining Agent policy. These settings
prepare configuration only; they do not qualify a writable backend or enable
native author roles.

The launcher validates the selected policy with the installed Agent in
disposable work, cache, state, and credential directories before Compose or
enrollment. It leaves live Agent state alone and removes those temporary
directories. Registration must advertise Factory v3 execution before startup
is accepted. This checks the advertised contract; actual backend qualification
and successful Job execution still need their released backend tests. Repeat
the Agent policy flag on subsequent `up` commands. Changing a published Agent
policy requires reset and never silently enables a fallback backend.

The catalog supplies exact published references and qualified profiles; the
launcher does not create Flow Definitions, select node names, infer model
aliases, or provide missing credentials. JEV must use an installed connector
profile. The existing Codex fixture proves the execution boundary only and
does not qualify an author, reviewer, verifier, delivery, or promotion profile
for the complete Factory pilot. Provider credentials remain separate from the
catalog and ordinary stand credentials.

A `codex` profile may explicitly select `reviewer: {"evaluator": REFERENCE}`
for an independent typed review. This requires an evaluator credential purpose,
read-only review mode and an exact `candidate_capture_tool`; capture, writable
tool control and response-limit overrides remain unavailable for that role.
The evaluator reference changes the immutable task digest. The Node must
explicitly select the complete committed Evaluation Plan and Evidence Manifest,
the exact candidate and the real selected CriterionPack Artifact bytes. The
server qualifies the result records and constructs the Assessment, including
its model, prompt, Plan and result provenance. A model-provided Assessment
object grants no authority. Omitting `reviewer` preserves ordinary observation
profiles and their task identities. These installation checks do not substitute
for the complete released-product pilot.

Install non-model programs in the catalog's optional `commands` array. Each
entry supplies `identity`, `plugin`, `executor`, `build_configuration`,
`pipeline_node`, `program`, `input_destination`, `parameters`,
`project_permissions`, `local_permissions`, and `outputs`; an optional
`candidate_capture_tool` pins the accepted candidate producer. These are exact
versioned references, not logical Flow or node names. Profiles sharing an
`executor` use one native binding, with the immutable task digest selecting
the installed program. The Build Configuration must also be offered by the
same Project's installed choices.

Both Project and local plugin grants must equal the complete approved Octa
runtime inventory by plugin identity and SHA-256. The Agent compares the signed
set with its installed `Octa.lock`; a subset does not describe that installation.
The admitted Node's plugin grants must retain that exact inventory as well.
The profile's primary `plugin` selects the immutable operator program and its
output contracts. Approving the runtime inventory does not add external
executables, tool control, network, secrets, or workload identities: hermetic
commands continue to reject those grants. Inventory changes require an explicit
profile, task digest, Flow binding, and Agent policy update; admission never
adds plugins automatically.

`program` contains the installed Octafile string, finite `tasks`, optional
`workspace_root`, and `credential_profile` (which must be absent or null for
hermetic commands). The Octafile uses the released Octa format. Its dedicated
installed-source type accepts nonblank YAML or JSON up to 64 KiB of UTF-8,
preserving indentation and line endings in the exact task digest. Unsupported
control characters are rejected. Human-readable Factory summaries retain
their separate 4 KiB limit. Declare outputs in the Octafile's `reports` or `artifacts`
as well as the profile's output contracts; creating a file alone does not
publish it. With task `dir: /workspace`, declare paths relative to that workspace,
such as `output/result.json`; the shell may write `/workspace/output/result.json`.
The Agent rejects absolute output declarations. Source and protected inputs
remain read-only; writable paths are limited to output and scratch.

The static program is published separately from frozen input JSON. Neither
Flow data nor a returned report can supply replacement instructions or
provenance. The `executor` reference selects the server capability and does
not require inventing an Agent external executable. Actual execution still
requires the exact released plugin and independently qualified backend.

Protected validation additionally publishes
`/octacity/protected/validation-input.json`. Its `changeset_id`, `candidate`,
`tests`, `input_digest`, and ordered `classes` come from the original verified
candidate and retained test plan. Use these identities when forming the
validation report; neither report JSON nor arbitrary Flow payloads may replace
them. This descriptor contains no private test bodies. Reserve at least six
non-test input slots in the frozen plan: three compiler documents, the
candidate bundle and capture manifest, and the private test inventory.
Private test files require their own slots and retention through the Job's
deadline. The compiler checks the complete manifest before signing.

The same catalog keeps the remaining roles explicit:

| Catalog array | Installed contract |
| --- | --- |
| `codex` | Exact author or evaluator profile, with its separate credential purpose and optional trusted capture policy. |
| `review_planning` | An exact `identity` and immutable `profile` describing the independent review plan. |
| `evaluation_decisions` | An exact action `identity` and `profile` with `action`, immutable `policy`, and all five `{disposition, outcome}` contracts. The policy contains `version`, `required_evidence`, `required_evaluators`, `quorum`, `severity_threshold`, `indeterminate_policy`, and `failure_outcome`; its canonical digest is bound into the action identity. |
| `protected_test_authors` | Entries contain `command` using the ordinary static command format and canonical `policy` containing protection limits under `policy`, exact `inventory`, and finite private `files` mappings. |
| `protected_validation` | `profiles` of static commands, `inputs` containing `author_profile`, `policy`, `inventory`, and `capture_tool`, plus distinct declared `report` and `facts` contracts. Set `accepts_supplement` in `inputs` only for installed programs that consume the supplemental inventory. |
| `protected_validation_evidence` | Exact action `identity`, evidence `profile`, and the original author/policy/inventory/capture references used to verify and publish validation evidence. |
| `delivery` | An exact action identity and outcome, private `adapter_root`, content-derived `policies`, and bounded process timeouts. |
| `promotions` | An exact trusted-action `identity` and static command `profiles`; each command's executor and physical plugin must equal that identity. Optional `deployment_authority` explicitly selects the separately qualified external-target role. |

Author and evaluator credentials remain Agent-local; Delivery credentials stay
in the separate server package. Hermetic validation and promotion command
profiles receive no model, network, secret, external-tool or workload-identity
grants. Installing a role does not connect it to a Flow: publish explicit
definitions with the exact references and task digests. None of these arrays
supplies an implicit business graph or chooses logical node names.

An external deployment uses `promotions[].deployment_authority` with `identity`
and `version` policy keys, an immutable `environment` reference, a canonical
HTTP(S) `endpoint`, and optional logical `credential_profile`. The authority
constructor recomputes its domain-separated reference; every command's
`identity` must equal that reference. Changing the target, environment or
credential requires repinning the command identity and task digest. URLs with
userinfo, query or fragment are rejected. Credential bytes remain Agent-local.

This deployment role permits exactly the endpoint's derived host and its
optional single credential, under both project and local ceilings. It requires
the complete approved plugin inventory, readonly Source and protected inputs,
and writes only to output/scratch; external executables, tools and workload
identity remain unavailable. Dispatch and retained-output verification use the
same installed qualification and approved toolchain. The static program receives
`/octacity/protected/deployment-target.json` with `authority`, `environment`,
`endpoint` and `credential_profile`, alongside the independent frozen promotion
plan. This concrete adapter accepts one environment per action. Installation
alone does not establish a deployment effect or a successful post-check.

A protected-test author is installed as a Reasoning capability under its exact
command executor identity. Its command identity digest must equal the canonical
policy digest; changing a private file name, class or path requires repinning.
The static command publishes only its declared private files. Before ordinary Job
success, the server verifies the signed command and derives the inventory and
public handoff from actual published file IDs under the current Lease fence.
Completion retries reuse those publications. Ordinary commands retain their
existing completion path.

The author observer keeps private files and inventory as opaque Artifacts; only
the schema-checked handoff becomes Flow data. Readonly candidate inputs require
an explicit trusted capture verifier. Authoring cannot combine promotion or
private validation roles, model/network credentials, protected tools, or Source
writes. Leave one Artifact-list slot beyond private files plus inventory and
handoff so undeclared publications remain detectable. Installing this role does
not qualify its generator or complete the released-product pilot.

Promotion command installation explicitly enables its separate input role.
`/octacity/protected/promotion-input.json` contains the original frozen `plan`
and `plan_digest`, including the exact candidate, environment references,
observation policy and configured disposition criteria. The command must use
these facts for its deployment observation. Reuse the exact trusted candidate
capture pin; an installation cannot infer it from returned JSON. Ordinary
commands do not acquire this role from their node kind. Promotion and private
test validation are separate compiler roles and cannot be combined. The
ordinary CI/CD system remains responsible for rollout and rollback; the
Factory adapter qualifies its observation against the frozen plan.

Readonly Codex profiles may include `candidate_capture_tool`, an exact
`ImmutableReference` to the trusted capture implementation accepted for retained
candidate provenance. It does not grant model commands or writable source access,
and it does not change the task digest. Omitting it preserves candidate rejection.
The runtime candidate reader and released backend isolation still require separate
qualification; setting this field alone does not enable the complete pilot.

Installed Codex policy can also declare `tool_response_limits` with positive
`per_call_bytes` (at most 4 MiB) and `total_bytes` (at least the per-call bound).
These are independent reader quotas, never inferred from Artifact or report
publication limits. They become part of the immutable task digest and signed
`tool_control.response_limits`; a tool-using compiler refuses absent limits.
Tool-free profiles may omit this field and preserve their earlier task identity.
This policy does not qualify a helper or enable author/tool roles by itself.

A Codex entry can explicitly select `"execution_mode": "protected_tools"` with
`"credential_purpose": "model"` and finite `tool_response_limits`. It must omit
both `capture` and `candidate_capture_tool`. Its permissions must select protected
tools, the model credential, the three CodeX record outputs, and read-only or no
Source mount. This mode grants neither source writes nor candidate reconstruction;
independent evaluator profiles continue to use their separate credentials.

The private loader requires exactly one installed `tool_risk` entry with the same
`base_task_digest`, complete `build_configuration` reference and Project. It derives
the compiled provider policy from that binding. A missing, ambiguous or outdated
binding fails installation; it never silently becomes deterministic tool execution.
Omitting `execution_mode` preserves the existing review and capture profiles and
their task identities. The Agent must separately install and qualify its bounded
protected-reader runtime; declaring server metadata alone does not qualify it.

Install server-side Decision Signal connectors through a separate private
catalog, repeated on each `up` alongside the Factory profile:

```shell
tools/local-stand up \
  --factory-profiles /absolute/private/path/factory-profiles.json \
  --factory-signal-connectors /absolute/private/path/signal-connectors.json
```

The connector catalog has this outer format; both referenced files must have
absolute paths and mode `0600`, as must the catalog itself:

```json
{
  "version": 1,
  "connectors": [
    {
      "kind": "jev",
      "credential_profile": "routing-key",
      "configuration_file": "/absolute/private/path/jev-settings.json",
      "credential_file": "/absolute/private/path/jev-api-key"
    }
  ]
}
```

The launcher copies adapter configuration as opaque bytes and rewrites only
these file references. The credential profile must match the corresponding
Signal binding: connector discovery resolves that alias and the exact provider
capability together. A routing binding cannot select a connector installed with
another credential alias. It publishes profiles, connector configuration and keys
atomically in the immutable private server bundle. The Factory overlay mounts
that bundle read-only; the entrypoint copies only bounded connector files to
the private runtime directory and gives ownership to the unprivileged server.
Connector inputs never enter the Agent policy or ordinary stand credentials.
Changing any published input requires resetting the disposable stand.

The installed adapter interprets its own configuration. The built-in `jev`
adapter requires `version = 1` and JSON fields `endpoint`, `capability`,
`credit_cost_micro_units`, and `timeout_milliseconds`; its API key is read
separately. The endpoint's actual host must be granted by the corresponding
Factory Signal binding. An unknown adapter kind, malformed private file or
ungranted destination fails installation. Custom adapters implement the neutral
Decision Signal provider contract and are registered by server composition;
the file catalog discovers only adapters installed in this server binary.
Installing a connector does not qualify an execution backend or complete the
released-product Factory pilot.

Delivery processes have a separate private installation:

```shell
tools/local-stand up \
  --factory-profiles /absolute/private/path/factory-profiles.json \
  --factory-delivery-bundle /absolute/private/path/delivery-adapters
```

The supplied directory contains the installed provider registry, including its
`adapter.toml` manifests, pinned Linux ARM64 executables, opaque provider
configuration, private credential files and input directories. It uses the
existing Delivery process protocol; the launcher does not interpret a forge
API, select a Flow/node, or grant delivery credentials to the Agent. Keep
directories owner-private (`0700`), data files `0600`, and executables `0500`,
`0700` or `0755`. Links and special files are rejected. The package is bounded
to 1,024 entries, four directory levels and 512 MiB total; individual executable
and data bounds are 256 MiB and 4 MiB respectively.

The launcher publishes this package atomically with the immutable server
bundle. The entrypoint copies it into `/run/octacity-delivery` with private
permissions and ownership of the unprivileged server. Point installed delivery
profiles at that container path; provider configuration must use container
paths for its own dependencies. The native registry independently verifies
the exact executable and protocol capabilities. Delivery policy references
must match their complete computed content digest and the adapter's pinned
configuration digest. Installation performs no publication or credential
resolution. Changing a published package requires a deliberate stand reset;
`down`, `status`, `logs` and `reset` use the installed overlay automatically.
Repeat the same Delivery bundle option on each subsequent `up`, alongside the
Factory catalog and any separately installed Signal connector options.

To make an installed publisher selectable in the Console, include its exact
`identity` as a `node_capability` in the target Project's catalog and supply the
optional `receipt_schema` on its `delivery` profile. Use the normalized Flow data
schema whose reference matches `outcome.schema`. The Console receives the
publisher and target references, successful outcome and receipt schema. The
adapter settings and credential values remain private. Authorizing the action,
adapter, host and credential profile still requires the Project access policy.

Only the Factory overlay increases private runtime storage for bounded profile
and connector inputs and installs an executable private tmpfs for Delivery.
The ordinary Compose profile keeps its existing mounts. Retained delivery
inputs are reconstructed from Project-owned, digest-verified Artifact records;
the tmpfs is disposable and is not authoritative state. Existing Factory/Build
retention holds preserve objects needed by active or held Runs. Retention must
cover the complete configured execution and review window; clearing an input
directory cannot make an expired or missing Artifact valid again.

`/health/ready` remains the ordinary CI/CD readiness endpoint.
`/health/factory` reports the enabled Factory capability independently, so a
degraded connector must not prevent ordinary sample Builds from running. The
default lifecycle and sample Build verifier require no Factory credentials.

The health commands above verify the gateway and server. The integration
verifier additionally checks the built UI entry point, exactly one local Pool,
exactly one online macOS ARM64 Agent, its Linux ARM64 Microsandbox target, a
cancelled shell process tree with no accepted partial output, the Agent's
return to idle readiness, deterministic Codex success, overflow, and
cancellation inside Microsandbox, a subsequent ordinary successful Build and
Job with no Factory state, and an artifact uploaded to and downloaded from
MinIO. The Codex fixture is a release-inventoried local script with no network
access or model credential. Its trace/result/provenance and complete Job event
stream are scanned for prompt and credential canaries; failed and cancelled
runs must publish no partial output and the Agent must return to idle after
each case. This is execution-boundary evidence, not a Factory deployment or a
real model call.

The selected commit must already be committed and fetchable from the supplied
public HTTPS GitHub repository. The receipt path must not already exist:

```shell
SOURCE_REVISION="$(git rev-parse HEAD)"
RECEIPT="${OCTACITY_LOCAL_STAND_ROOT:-$HOME/Library/Application Support/OctaCity/local-stand}/evidence/vertical-slice.json"
python3 tools/verify_local_stand_integration.py \
  --root "${OCTACITY_LOCAL_STAND_ROOT:-$HOME/Library/Application Support/OctaCity/local-stand}" \
  run \
  --source-repository https://github.com/OctaHive/OctaCity \
  --source-revision "$SOURCE_REVISION" \
  --receipt "$RECEIPT"
```

Prove that repeated convergence does not duplicate the Pool or Agent:

```shell
tools/local-stand up
python3 tools/verify_local_stand_integration.py \
  --root "${OCTACITY_LOCAL_STAND_ROOT:-$HOME/Library/Application Support/OctaCity/local-stand}" \
  observe --receipt "$RECEIPT"
```

Prove that PostgreSQL metadata and the MinIO object survive a complete ordinary
restart:

```shell
tools/local-stand down
tools/local-stand up
python3 tools/verify_local_stand_integration.py \
  --root "${OCTACITY_LOCAL_STAND_ROOT:-$HOME/Library/Application Support/OctaCity/local-stand}" \
  observe --receipt "$RECEIPT"
```

Use a new receipt filename for another verification Build. The receipt contains
resource identities and the artifact digest, not credentials, but it remains a
private mode-`0600` file below the stand root.

## Automatic cleanup of test image caches

`tools/local-stand up` and `tools/factory-stand` reclaim abandoned Microsandbox
test image caches before preparing native installations or building images.
There is no background service or timer. The packaged triage qualification
records its disposable SDK home before configuration or image import, and stops
its whole process group before releasing that home on success, failure or timeout.
A missing setup receipt does not prevent cleanup of a marked test cache.

Startup only considers private, invoking-user-owned `ocm-<uid>-<identity>` homes
with a matching `test-environment.json` ownership record. It checks the entire
recorded process group, so a surviving child protects the cache even after its
leader exits. A live group, busy cleanup lock, unsafe path, malformed ownership
record or failed process inspection leaves the cache untouched. Concurrent
cleanup passes lock the same ownership record.

The startup fallback removes only `microsandbox/cache` from an inactive marked
test home. It retains job state, pending assignment refusals, database records
and evidence. Working stand homes and old unmarked directories are deliberately
excluded: an old modification time alone is not proof that an environment is
disposable. Retained guest archives and Docker volumes are not part of this
image-cache cleanup. Startup reports the number of reclaimed test caches;
unsafe candidates produce a warning without preventing startup.

## Automatic cleanup of Rust build caches

Both startup commands also reclaim inactive debug output in this checkout's
`target/debug` and `target/<directory>/debug` before initialization and native
image builds. Only invoking-user-owned, non-symbolic Cargo profiles containing
`deps`, `.fingerprint` and a regular `.cargo-lock` are eligible. Unknown target
directories and external `CARGO_TARGET_DIR` locations are left alone.

The shared policy in `tools/local_stand_rust_caches.py` expires profiles whose
newest output modification is at least 24 hours old. When eligible debug output
exceeds 8 GiB in total, startup removes the oldest inactive profiles until it fits
that budget, even if they were built today. Cleanup removes whole profile contents
so Cargo can rebuild consistent fingerprints and dependencies. It retains the
profile directory and the original `.cargo-lock` inode.

A live Cargo, rustc, rustdoc, clippy-driver or executable in this checkout's target
directory postpones cleanup. Each removal also holds Cargo's nonblocking exclusive
build lock and checks processes again; another build either protects its output or
waits for that same lock before writing. Busy or unsafe caches are skipped.
Failed process inspection or filesystem errors are reported without preventing
startup; an interrupted removal may leave partial build output for Cargo to
rebuild. Protected caches may temporarily exceed the size budget.

Release output, including `target/local-stand-native/release`, installed native
tools, guest archives, image-recovery copies, Agent state, credentials, database
volumes and Run evidence are preserved. No daemon, Cargo download-cache purge or
Docker image pruning is involved. Startup reports how many debug caches it
reclaimed; the next local Rust test/build can take longer after cleanup.

## Destructive reset

Ordinary `down` preserves data. With Docker available, omit confirmation to
preview the host paths and Compose-managed named volumes for this project:

```shell
tools/local-stand reset
```

The preview intentionally exits unsuccessfully after printing the targets and
deletes nothing. Review them, remove optional Keychain trust as described
above, and only then run the exact confirmed command:

```shell
tools/local-stand reset --confirm DELETE-OCTACITY-LOCAL-STAND
```

Reset stops the verified Agent and Compose project, removes the project's
volumes, including `octacity-local_postgres-data` and
`octacity-local_minio-data`, and then removes the resolved stand state root.
The next `up` performs a clean bootstrap.
Container images and repository build caches are not durable application state
and are not deleted by reset.

## Troubleshooting

### Portable CI startup tests cannot import a shared fixture

Run the startup contracts from the repository root. Both qualified module
selection (used by CI) and discovery are supported without adding `tools/tests`
to `PYTHONPATH`:

```shell
python3 -m unittest tools.tests.test_start_local_stand_agent
python3 -m unittest discover -s tools/tests -p test_start_local_stand_agent.py
python3 -m unittest tools.tests.test_native_agent_test_entrypoints
```

The Delivery validation worker startup test supplies a local sandbox archive
and rejects HTTP downloads. It checks startup of the separate worker and
image preparation without contacting GitHub.

Shared fixtures use their `tools.tests` package path. An unqualified
`from test_bootstrap_local_stand import ...` can work during discovery but fail
under CI module selection before any startup assertion runs. The entrypoint
regression executes both forms in fresh Python processes without `PYTHONPATH`,
so test order cannot hide the import failure. These contracts use temporary
files and fake lifecycle/transport implementations; they do not start a real
stand or pipeline.

### A saved Run cannot find its guest after a worker cache reset

Stand startup registers both Agents without importing historical images. Factory
setup only qualifies the guests selected for the current installation. Before a
Build starts, its Agent checks its own cache for the exact pinned image. On a
miss, it looks up the registry, repository and digest in `triage-guest` and
`delivery-guest`, imports only the matching archive and verifies the digest and
guest platform. The published reference keeps the Job's tag and digest.
A complete cache hit needs no archive read. A missing or mismatched historical
archive stops preparation of the affected Build with an image diagnostic. The
original Run keeps its image pin.

Each Agent keeps its own writable cache. Preserve the original
`triage-guest/<identity>/image.docker.tar` and
`delivery-guest/<identity>/image.docker.tar` files with their `image.json` receipts
while saved Runs need them. Preserve the corresponding installed profiles,
published configurations and private Build inputs. A package cache hit cannot
replace a missing guest image. A warm guest cannot replace expired or missing
protected inputs.
For a selected installation guest whose archive is missing, the installer can
still qualify a complete native cache entry with its original digest and Linux
ARM64 platform. The installer checks the materialized image filesystem. If the
selected guest is unavailable, installation reports its archive path and exact
image reference.

Guest archives are retained inputs, including those under older content-addressed
directories. Use the reference-aware cleanup below to retire images used only by
terminal historical Runs. Native-cache recovery helps when the archive alone was
removed. A cold cache still needs an original archive. Keep the recovered native
cache when that archive has been lost. Normal automatic cleanup only reclaims
marked disposable test caches.

#### Prune historical Delivery archives

With the stand already stopped, preview the exact images and allocated bytes
eligible for pruning, then apply the same check and remove the eligible files:

```sh
tools/local-stand prune-delivery-archives
tools/local-stand prune-delivery-archives --apply
```

The launcher uses the lifecycle lock and a network-disabled, disposable copy of
the managed PostgreSQL volume. The original is mounted read-only. The pinned
PostgreSQL image from the stand's Compose configuration must already be available
locally. Docker needs memory for the copy while the inspection runs.

The check protects current configuration and installed runtime bindings, active
Runs (including technically stopped Runs), and open PR rework. It uses exact image
digests across tags. Only image files used exclusively by completed or cancelled
historical Runs are eligible. Unknown ownership, unsupported database schemas,
or an incomplete inspection preserve the affected images.

The command keeps image receipts, all Run history, published configurations,
Triage and Delivery settings, and Agent caches. To execute a historical Job after
pruning and a cache reset, restore another verified copy of its exact image.
The cleanup does not start stand services or execute a Pipeline.

Before a cold guest import, the shared native importer checks free space on the
target Microsandbox cache filesystem against the archive size plus the required
reserve. The installer and the running Agent use the same calculation. It sums
the configured work, state and Octa cache margins for roots on that filesystem.
If a retained copy fails the space check or runs out of space during extraction,
the Agent checks the next exact copy with the same reserve. If all copies are
rejected, a space error takes precedence over other archive errors. The preflight
error reports available, required, archive and reserve bytes and the cache path.
An extraction space error reports current free bytes and the cache path while
keeping command output private.

Extraction uses an isolated cache on the destination filesystem. The importer
checks the exact manifest digest, image platform, runtime defaults and ordered
layers before publishing a pinned reference. The Agent checks other cache
aliases for the same digest when one is unusable. It can reuse verified layers
under an earlier tag and repair a missing VMDK without extracting the archive.
If an alias cannot be read, the Agent can still restore the exact image from a
retained archive. If a matching archive is damaged, the Agent tries the next
retained copy for the same repository and digest and verifies it before publishing
the image. Checking a valid VMDK only reads its descriptor and backing paths,
lengths and offsets. As in the SDK, `createType` and geometry values may be bare
or enclosed in one pair of double quotes. The SDK repairs invalid descriptors.
The Job's original deadline and cancellation cover waits on cache locks during
lookup and publication. Run details show the linked OCI image alongside
environment preparation failures, including timeouts, for authorized viewers.

To recover an older Run, open its failed step and note the pinned OCI reference
and affected Agent. If a valid cache entry is gone, restore the original
archive and receipt from backup under the configured archive root. Preserve
the sole verified cache entry if the archive has been lost. Confirm free
space on the filesystem of the cache path from the diagnostic. Resume the
original Run, or use its technical retry when available. Starting the stand
again registers workers and qualifies its current installation guests.
The affected Job triggers restoration of its historical image. A different
image, a new Flow version or a new Issue launch cannot recover that Job's
identity. See [backups](backup-restore.md) for the corresponding stand state.

#### Check disk use before setup or recovery

Run `df -h` for the stand root and for the Microsandbox cache path reported by
the installer or Agent. Use `docker system df -v` to inspect Docker layers,
build cache and volumes separately. These can share one physical disk with
the stand archives and the two native Agent caches. Exporting an image leaves
a retained archive. A cold import uses temporary space on the destination
filesystem, then keeps the verified image in that worker's cache. Offline UI
preparation and a cold OpenAPI export also use the Job's writable scratch space.
The import check needs the archive size plus the destination's Agent reserves.
Leave room for the rest of the operation, including the Build's scratch limits.

If the space check fails, use the `available`, `required`, `archive` and
`Agent reserves` values in the diagnostic for the affected filesystem. Reclaim
disposable exports, finished test workspaces or verified rebuildable caches.
Keep the stand volumes and any archive or cache entry that is the only
recovery copy of a saved Run. Once space is available, repeat the affected
installation or Job preparation under its original binding. See
[automatic cleanup of test image caches](#automatic-cleanup-of-test-image-caches)
for the test-owned paths handled by stand startup.

#### Verify legacy image recovery in a disposable environment

The Linux Microsandbox release check runs this recovery with disposable Server,
PostgreSQL and MinIO services. It pauses a real Run, restarts the Server and
requires fresh registrations from both Agents in their respective Pools with
empty image caches. Their temporary state roots share the runner's short parent
directory so the Unix sockets fit independently of the run and attempt IDs.
The same Run dispatches one successor to each Pool and each
Agent restores only the retained image. For a manual run, use the isolated
authoring fixture inputs and set `OCTACITY_CONTRACT_MICROSANDBOX_IMAGE_ARCHIVE`
to the archive used to preload `OCTACITY_CONTRACT_MICROSANDBOX_IMAGE`. The
fixture admits the manifest digest reported by Microsandbox for that archive.

```sh
cargo test --locked -p octacity-release-harness --test factory_manual_authoring \
  retained_run_recovers_its_guest_with_both_agent_caches_cold -- --ignored --exact
```

A backend startup refusal or a runner failure before its task command now produces
durable Agent `execution_not_started`
evidence with measured preparation time. Factory uses that positive fact to
settle a first single-Job infrastructure failure, release the execution slot,
and display a stopped Run with its startup explanation. No runner/model
reports are fabricated. Missing/truncated evidence, a task-start event, or an
operation with earlier retries remains unknown consumption. Historical failures
without this evidence cannot be relabelled as zero consumption retroactively.
Credential checks retain a closed stage/cause through the durable Job events,
node stop receipt and Run details: account refresh, authenticated rate-limit
read, model discovery, timeout, native client/protocol failure, invalid session,
or required stand sign-in. A failed RPC records its stage; it does not prove that
a session was revoked. Run details show the corresponding action instead of
always recommending a new login. Historical generic `credential_access` events
remain readable without inventing a more specific cause. Provider response
bodies, stderr, tokens and file contents are never included.

The stand checker uses fixed public exit statuses 80–86 for those seven causes
in that order. Status 75 remains retryable session contention; unknown nonzero
statuses retain the historical generic access failure. The Agent also records its
own checker timeout. No task backend is started after any failed check. If a historical failed Build is independently confirmed stopped but has
no trustworthy usage, the Run stops with unknown/incomplete consumption instead
of waiting indefinitely for model reports.
The supervisor records its actual protocol phase; a partially written task command
is excluded because the runner may already have consumed it.

### Rustup downloads development components during an image build

The checked-in `rust-toolchain.toml` requests `clippy` and `rustfmt` for
development. The pinned Rust images contain a minimal compiler toolchain. If a
Docker build logs `syncing channel updates` and then fails to resolve
`static.rust-lang.org`, rustup may be trying to install those additional
components even though the compiler is already present. Clearing build caches
can expose this previously cached step.

The shared GNU builder and the Alpine Factory control builder explicitly select
the image's own `RUST_VERSION` through `RUSTUP_TOOLCHAIN`. They keep the pinned
compiler and do not install the repository's development components. This does
not make a cold build offline: image pulls, source archives and Cargo dependency
downloads still require network access. After updating and committing the
Dockerfile, rerun the same `tools/factory-stand` command with the original root
and installation arguments. The launcher builds committed `HEAD`.

The regression runs the real `factory-control-builder` and `openapi-builder`
stages with dependency-free fixture packages and Docker build networking disabled:

```shell
OCTACITY_TEST_DOCKER_BUILDS=1 python3 -m unittest discover \
  -s tools/tests -p test_build_local_stand_server.py \
  -k test_rust_builders_use_the_image_toolchain_without_installing_development_components
```

With the pinned images available, both cases failed before the fix on rustup's
channel download (Red); both stages built successfully afterwards without build
network access (Green). This checks toolchain selection, not a complete Server
or stand rebuild. Without the opt-in flag the Docker regression is skipped.

### Docker API is unavailable

Start OrbStack and verify that the active Docker server reports `linux/arm64`:

```shell
docker version --format '{{.Server.Os}}/{{.Server.Arch}}'
docker compose version
```

Do not switch the stack to an amd64 engine; every container input is pinned for
Linux ARM64.

### Port 8443 is already in use

The host and Compose sides intentionally share fixed port `8443`; changing only
the published port would invalidate Agent, cache, and presigned object origins.
Find the listener, stop the owning application, and retry:

```shell
lsof -nP -iTCP:8443 -sTCP:LISTEN
```

### Native Microsandbox preflight fails

Inspect the bounded native logs:

```shell
tools/local-stand logs --tail 500
```

The detailed preflight is stored under
`logs/microsandbox-preflight.log` inside the private stand root. Confirm that
the host is Apple Silicon, the staged files have not been modified, and macOS
still permits native virtualization. Retry `up` after correcting the host
condition. Do not mount `/dev/kvm`, run a privileged Microsandbox container, or
enable Host, Native, containerd, or Apple VF as a fallback; those actions would
change the isolation contract.

### Startup fails after an interrupted attempt

Run `status`, inspect logs, and perform an ordinary `down` before retrying:

```shell
tools/local-stand status
tools/local-stand logs --tail 500
tools/local-stand down
tools/local-stand up
```

The launcher repairs stale ownership records without signalling an unrelated
process. Do not manually delete PID files or named volumes. Use confirmed
`reset` only when loss of all local stand data is intended.

Factory bootstrap and the final gateway use different caller identities, so
their idempotency receipts are separate. If pool creation returns HTTP 409,
bootstrap looks up the existing `local-macos-microsandbox` pool and reuses its
current ID and version only when its policy exactly matches the standard stand
policy. It does not overwrite a customized pool or ignore other API failures.
This allows an interrupted Factory startup to resume without resetting data.

### A retained Triage Configuration returns HTTP 404

After the gateway becomes ready, Factory checks the exact Triage Configuration
recorded in `evidence/factory-triage.json`. If the Server returns HTTP 404,
startup reports the Configuration ID, version, and Project. This can happen when
the host state is reused with a recreated PostgreSQL volume or a database backup
that predates the saved receipt. Startup keeps the receipt and stops before
republishing the pipelines. Restore the matching state and database using the
[backup and restore guide](backup-restore.md). For disposable data, follow the
[destructive reset](#destructive-reset) and repeat the
[clean Factory installation](triage-and-delivery-ui.ru.md).

### Agent registration expired while the stand was stopped

Registrations have a server-controlled lifetime. A stopped Agent can therefore
retain an expired registration even when its database and host state are intact.
The launcher renews server-confirmed expired registrations before process launch,
using the same shared check for the primary and validation Agents. Run the usual
`tools/factory-stand` command again from the updated checkout. Valid registrations
and an already running Agent are retained. A saved one-time enrollment may have
expired while images were prepared or after an interrupted startup. The shared
startup check replaces it with fresh enrollment for the expected existing Pool,
immediately before process launch. Historical guest images are prepared when
a Job needs them.
Bootstrap preserves pending enrollment locally instead of replaying its original,
potentially expired issuance. Failed checks leave the credential untouched and
report a registration error before launch.

Registration recovery requires the existing enabled, idle Agent and its expected
Pool. For pending first enrollment, when no Agent exists yet, the Pool must still
exist and match the explicit validation receipt or standard primary Pool name.
Ambiguous or incomplete discovery fails closed. This does not reset volumes,
rotate revoked registrations, recreate a missing registered Agent, or grant a
different Pool policy. If startup previously failed with `HTTP 401:
credential_rejected` while the credential was still enrollment, rerun the usual
command; do not delete credentials or edit pipeline bindings.

### Agent registration fails after Docker volumes were recreated

If Compose reports newly created PostgreSQL/MinIO volumes while the private
stand root still exists, the server and host state belong to different
installations. The Agent can exit before readiness with `HTTP 401:
credential_rejected` in `logs/agent.log`: its retained registration credential
is unknown to the new database. Factory resource and Run receipts are also
stale. Increasing readiness timeouts or deleting only the credential cannot
restore the original installation.

Restore the matching database and object-store backups if those data are
needed. For a disposable stand, use the confirmed reset procedure above to
clear both host and server state together, then run `tools/factory-stand` to
create a fresh disabled triage installation. The launcher does not reset data or
replace a rejected credential automatically.

### Browser reports an untrusted certificate

Use `curl --cacert` to distinguish trust configuration from server readiness.
If curl succeeds, either keep using the explicit CA or add the public CA to the
user Keychain. Never bypass certificate validation or trust the private key.

## Non-production limitations

- The management API has no login, session, RBAC, or per-operator identity.
- The stand is loopback-only and has no supported remote exposure.
- PostgreSQL and MinIO are single local instances with no backup automation.
- The generated CA is local and not externally trusted or automatically
  rotated.
- Resource ceilings protect individual Agent operations but are not production
  capacity planning or hard macOS filesystem quotas.
- Passing the integration verifier proves this development topology only. It
  does not replace release-candidate packaging, the Agent Ready matrix,
  production security review, disaster-recovery rehearsal, or release
  qualification.

The native Factory stand uses published [Octa 0.11.4](https://github.com/OctaHive/octa/releases/tag/v0.11.4).
The pinned release archive, upstream source revision, checksums and GitHub build
provenance form its installation identity. The Codex adapter observes
exited child processes when Unix child-exit notifications are blocked or missed,
so a finished process cannot leave the step waiting until its execution deadline.
Event schema v6 retains sanitized, ordered model-message chunks and adds typed
failure codes for rejected Codex event streams. The Agent's declared range in
`packaging/release-contract.json` includes the pinned SDK and runner's schema
and supports existing schema-v5 runtimes. The native packager copies this
contract into the Agent archive; JobSpec policy derivation checks the packaged
range against the runner's advertised schemas before admitting execution.
No local Codex adapter patch or
plugin replacement is applied. Codex runs from
its own writable scratch directory; output and exact writable source directories
are selected from the step's existing grants and installed capture paths. Octa resource paths and the read-only workspace
parent stay unchanged. The launcher installs matching plugin metadata under a
new immutable native installation. Compatible physical environment updates keep
the same logical contracts and require no Profile, Flow or Configuration
republication. New Runs resolve the current implementation; already admitted
Runs, deferred steps and retries keep their original programs and environment.
Existing installation directories must remain available to those Runs. Use the
ordinary **Update pipeline dependencies** draft preview and versioned publication
only for incompatible contract/settings/authority changes, not for a new image
or executable digest alone.

The installation catalog keeps separate executable aliases for every retained
role profile: the server uses those aliases to validate its exact binding.
Tester prepare/analyze modes share one model, so repeated upgrades retain only
one generated bare choice for each exact shared model reference. This prevents
duplicate model aliases from consuming the server's 256-choice limit per
category. Distinct model versions, role profiles, operator aliases and choices
with metadata remain intact; the retained audit input is not rewritten. The
projection is idempotent and also repairs catalogs already above the limit due
to these duplicates. No guest images, archives or saved Run bindings are removed.

Ordinary restart checks the installed Coder, Reviewer and Verifier instructions
against their exact compiler bindings, even when the Delivery budget, guest and
plugin are already current. Missing or older instructions select additive
immutable updates; matching instructions keep restart a no-op. Previously
published Profile and Flow pins retain their original instructions.
The active compiler catalogue contains only bindings compatible with the current
native plugin inventory. Before that selection, the updater retains the complete
installation input under `evidence/factory-runtime-catalog-<sha256>.json`.
New snapshots use the SHA-256 of the bytes written. Reordering keys in a JSON
object reuses the same snapshot. The installer also reuses a byte-identical
snapshot under an older filename, which remains available for recovery.
The archive uses the same 12 MiB limit for writing and recovery. This accommodates
the previous catalog, staged catalog and bootstrap evidence. The active catalog
retains its 4 MiB limit. Recovery reports the filename and reason for each
rejected archive. This includes invalid JSON, files above the archive limit,
invalid command input schema digests, contracts above the capability count
limit and reused credential profile IDs.
Before comparing candidates, recovery passes the relevant record collections in
bounded batches to `octacity-server factory-archive-records` in the packaged
image, without network access or running services. The command decodes the
records with the same Rust types as installation. It checks the original count
of `capabilities`, then sorts and deduplicates them using the installation's
normalization. It returns a digest for each typed record or the name of the
first invalid collection in the snapshot.
Recovery skips invalid snapshots and compares digests to collapse equivalent
records. A unique exact match restores the original archived declaration.
Historical native bindings can differ from the current installation during
this check. Installation preflight validates the full catalog, and the original
archives stay available for inspection.
This qualification runs during the first resume phase, before starting the
server with its newly verified JobSpec policy. It uses the version and digests
from the native installation's `job-spec-policy.json`, so retained Octa 0.9
compilers cannot prevent startup with an Octa 0.10 policy. Once the server is
available, the ordinary Delivery installer adds the current qualified compilers
using the retained bootstrap template. The full prior catalog remains archived.
Historical published profiles and Flows keep their original dependencies; the
update does not silently repin an earlier Run to the new executable.
The default stand also checks observation report references before starting the
updated server. It submits the observation contracts as one JSON batch to
`octacity-server factory-observation-schemas` in the newly built packaged server
image, with no network, credentials or running services. The Rust contract owner
returns canonical report references, both for this compatibility check and for
newly installed verification commands. Python does not reconstruct the report
shape or imitate Rust JSON serialization; fractional enum values and supported
decimal-string integer bounds retain their native identities.
A report schema change retires incompatible command compilers
from the active catalog and retains the original catalog under
`evidence/factory-runtime-catalog-<sha256>.json`. The current catalog still passes
the strict server loader and ordinary atomic installation preflight; no schema
check is weakened. Recovery is idempotent and its normal rollback preserves the
previous configuration if preflight/startup fails. Delivery then installs current
compatible command pairs. Historical publications retain their pins; select the
current commands in a new Flow/Configuration version to execute after retirement.
For explicitly listed MCP tools behind Octa's required blocking authorizer,
the adapter delegates the CLI approval to that hook. This avoids an interactive
Codex prompt before the existing Agent owner can check the invocation. Servers
without an explicit tool list and invocations without the required hook keep
their original approval behavior. The scoped tool still verifies the current
lease and admitted runner before accepting an ordinary Build.
Both workspace selection and unattended, explicitly authorized MCP execution
are included in that upstream release. Its installed compatibility metadata
must advertise `codex.execution-workspace.v1`; an older adapter is rejected.
The Delivery guest also includes `cmp` from the pinned Node image so a Tester
can write a POSIX shell check for exact file content, and local Git inspection
from the verified Debian UI toolchain so Reviewer can compare the candidate. The
image build checks both executables before publishing its immutable identity;
source mounts and tool authorization still determine what a step may do. The native verifier test
executes that comparison inside the isolated check namespace. A guest upgrade
retains the approved Coder write paths from its installed compatible profiles;
missing or conflicting retained scopes require an explicit operator selection.
The installation also declares the exact trusted Git capture implementation in
its capability catalogue. Selecting a Coding profile derives its required bundle,
manifest, capture report outputs and write scope automatically from the installed compiler;
these are separate from the model's tool permissions. Ordinary startup repairs
that declaration on older installations without changing retained Flow versions.
