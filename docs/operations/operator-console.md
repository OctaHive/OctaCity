# Operator console deployment

This runbook defines the supported same-origin deployment for the OctaCity
operator console. The console and management API have no operator login,
session, RBAC, or browser credential. Deploy this origin only on a trusted
operator network. It is not safe for public Internet exposure.

Access to this origin is management authority, not merely access to a read-only
dashboard. The label `Operator` describes the local console role and is not an
authenticated person. Do not deploy the console until network controls limit
the origin to the intended operators.

## Agent capacity and actions

Pool rows show online, enabled Agents accepting new Jobs divided by all visible
members. Clicking anywhere in a Pool or Agent row selects it; its disclosure arrow
only expands/collapses the branch. The Agent card links the Pool by name, keeps
presence separate from admission permission, and places **Actions** in the header.
**Disconnect Agent / Connect Agent** disables/enables new-Job admission after review,
preserving the connection, registration and current execution. Graceful and forced
process draining remain distinct confirmed actions. **Change pool** opens the existing
idle-only reassignment form instead of occupying the main card.

Work/state disks show observed free bytes alongside total capacity and the observation
time. Missing measurements or host details are explicitly not reported. Hostname and
DNS share one field: `hostname (fqdn)` when both differ, otherwise the single reported
name. Agent and Pool headings omit their IDs; stable IDs remain in routes and APIs.
Host facts come from the Agent; there is no inbound listener/port or CPU-rank metric.
Runtime inventory uses current provider-neutral `executions`, falling back to legacy
`runtimes` only when no current routes were published; the contracts are not added
together. Older Agent binaries continue to work, but need updating/restarting to
publish the new optional host details.

## Task workflow authoring

**Create workflow** opens an empty local canvas: no name, statuses or transitions
are copied from the Project default. The first added status becomes the initial
status; operators can select another initial status and configure terminal statuses
and permitted transitions. A draft may be cleared completely, but validation and
publication require at least one status.

Use **Add status**, then select a status card to edit its name, mark it initial or
terminal, or delete it in the properties inspector. Select another card and mark
it initial to change the workflow's single starting status. The inspector does
not duplicate the canvas with a status list or show technical IDs or manual order
controls; the arrows define permitted transitions. Only the selected status or
transition has editable fields; published default and catalog canvases remain read-only. Deleting
a status selects and focuses the first remaining card, or **Add status** when the
canvas is empty. Draft edits remain in component memory until reviewed publication.

The canvas arranges compact status cards left to right from declared connections,
with branches on separate rows. Connections enter on the left and leave on the
right. Return paths and parallel transitions use separate exterior lanes;
selecting an arrow keeps its head the same size. Transition labels fit the available
space and show an ellipsis when needed; selection and the tooltip retain the full name.

To add a transition, drag the connection point at the center of a status’s right edge
to another card. For the
keyboard equivalent, activate the handle with Enter, or choose **Add transition**,
select **From status** and **To status**, then choose **Connect statuses**. No
transition is added until the drop or confirmation. Escape, **Cancel connection**,
or dropping on empty space, the source itself or another canvas cancels the connection.
Select an arrow to edit its name, endpoints, allowed origins and required evidence
in the same inspector. **Remove transition** removes only that arrow and returns
focus to its source card. Editing retains its stable identity; parallel transitions
remain distinct. Both connection methods obey the generated transition limit and
use the existing workflow definition and validation/publication commands.

Drag a card to rearrange it; attached arrows follow. Escape or pointer cancellation
restores the card's position before the unfinished drag. Drag empty background to
pan, or focus **Workflow graph** and use arrow keys. **Zoom in** / **Zoom out** and
keyboard `+` / `-` change scale; **Fit graph** or `Home` fits the graph to the viewport.
Both zoom buttons and keyboard shortcuts keep the selected element anchored when
one is selected. Fit uses the content bounds, including exterior routes and labels,
rather than the minimum surface size.

On narrow screens, **Open properties** focuses the inspector below the canvas;
**Back to canvas** returns to the selected card or arrow. Keyboard focus reveals
clipped elements, reducing scale when the focused element is wider than the viewport.
Pointer focus does not move the camera while dragging; only events from the owning
pointer finish or cancel a gesture. These controls and status fields are labeled
in English and Russian.

Positions and camera settings remain in component memory, including when viewing
published definitions. Navigation sends no request, preserves status order and a
successful validation receipt, and adds no layout fields to publication. Reloading
reconstructs the default layout; neither drafts nor layout are saved in browser storage.

The supplied default uses the same editor and version-publication commands as
custom workflows. Removing a draft status also removes its incident transitions
and terminal selection. If it was initial, the first remaining status becomes
initial. These edits affect only the draft until reviewed publication. Published
versions and existing tasks' workflow pins remain unchanged; selecting a default
for new tasks is a separate action.

Choose **Validate draft**, then **Review publication** to check the named statuses,
initial/terminal selections, transition endpoints, origins and evidence requirements
before **Publish version**. Changing policy fields requires validation again;
moving nodes or changing the camera preserves it. If a publication response is lost,
**Retry same command** resends the frozen reviewed definition with the same
idempotency key and, for an existing workflow, the same version precondition.
After publication, open the workflow in the catalog and choose **Use for new tasks**
to review and confirm that exact version as the Project default.

If publication reports a version conflict, choose **Refresh current data**. The
local draft is retained, but publication stays blocked until **Validate draft** and
a fresh **Review publication** against the refreshed version. Nothing is resubmitted
automatically. A conflict while selecting the default similarly requires refreshing
and reviewing that separate selection again.

## Supported topology

Terminate TLS and serve the static console at one reverse proxy. Route only
`/api/v1` and `/health` from that origin to the private management listener:

```text
trusted browser --HTTPS--> nginx --private HTTP--> 127.0.0.1:8080
                              |
                              +-- /srv/octacity-console/current/index.html
                              +-- /srv/octacity-console/current/assets/*
```

Keep `management_bind = "127.0.0.1:8080"`, as shown in
[`server.reverse-proxy.example.toml`](../reference/examples/server.reverse-proxy.example.toml).
Do not publish that port through a host firewall, container port mapping, load
balancer, or another virtual host. The server ignores forwarded identity and
address headers; the proxy does not create an authenticated operator identity.

The browser and API must share one origin. The console uses relative
`/api/v1` and `/health` URLs with browser credentials omitted. Do not add CORS,
cookies, an injected API origin, an authentication token, or a forwarded-user
header to this deployment. The console virtual host strips authorization and
forwarded-identity request headers and does not expose upstream CORS headers.

## Nginx fixture

The checked-in [`deployment/console/nginx`](../../deployment/console/nginx/)
directory is the supported nginx contract. It contains one complete example
and three shared snippets also consumed by the local stand:

- `nginx.conf` terminates TLS, serves the SPA, and proxies to a loopback
  management listener;
- `routes.conf` keeps API, health, static-file, and SPA fallback behavior
  disjoint;
- `cache-map.conf` distinguishes content-hashed assets from mutable content;
- `security-headers.conf` applies the browser security policy to success and
  error responses.

## Release archive

Production builds compact the Russian message catalog against the English key
order to avoid shipping long translation keys twice. Both source catalogs remain
complete and type checked. The build rejects missing/extra keys, duplicates and
nonliteral entries; translation text is preserved. The build-plugin test exercises
the emitted module with reordered keys, Unicode and escaped text.

The platform-independent `octacity-console-<version>.tar.gz` release contains
the same `ui/dist` application consumed by the local-stand gateway. Packaging
does not rebuild or transform the SPA, so local stand and the downloadable
console cannot acquire different browser code paths. The archive is rooted at
`index.html` and contains content-hashed assets, release metadata,
`SHA256SUMS`, this deployment guide, the repository license, and the complete
copy-ready nginx fixture under `share/nginx/`. It contains no Node runtime,
package-manager metadata, source maps, or runtime API origin.

The canonical release contract declares both `application` (`index.html`) and
`proxy` (`share/nginx/nginx.conf`) components. Deploy a console only with an
`octacity-server` archive whose manifest has the same release version and exact
`build_inputs.octacity_revision`. The released-product verifier rejects a
mixed-version or mixed-revision pair before installation. The console remains
optional: the server archive and every REST workflow are complete without it.

After the locked UI build completes, create and verify the archive from the
repository root:

```shell
VERSION=0.1.0
REVISION="$(git rev-parse HEAD)"

python3 tools/package_console_release.py package \
  --distribution ui/dist \
  --version "$VERSION" \
  --octacity-revision "$REVISION" \
  --output "dist/octacity-console-${VERSION}.tar.gz"

python3 tools/package_console_release.py verify \
  --archive "dist/octacity-console-${VERSION}.tar.gz" \
  --expected-version "$VERSION" \
  --expected-octacity-revision "$REVISION"
```

The packager writes an external `.sha256` sidecar and verifies both it and the
archive before returning. The verifier independently rejects unsafe archive
paths and entry types, missing or extra checksum entries, modified payloads,
unhashed assets, development tooling, executable runtimes, source-bearing
output, and environment-specific management origins. Repeated packaging of
the same `ui/dist`, version, revision, license, contract, guide, and nginx
fixture produces the same archive bytes and release manifest.

For a downloaded release, verify the external sidecar before extraction and
then extract the complete archive into a new staging directory. Do not merge a
new asset set into a prior deployment directory.

For a source deployment, build the console and select the repository-owned
static and proxy inputs:

```shell
cd ui
corepack pnpm install --frozen-lockfile
corepack pnpm api:generate
corepack pnpm build
cd ..

STATIC_SOURCE="$PWD/ui/dist"
NGINX_SOURCE="$PWD/deployment/console/nginx"
RELEASE_ID="0.1.0-$(git rev-parse --short=12 HEAD)"
```

For a downloaded release, extract the already verified archive into a new
private staging directory, enter its root, and select the self-contained
inputs instead:

```shell
STATIC_SOURCE="$PWD"
NGINX_SOURCE="$PWD/share/nginx"
RELEASE_ID="$(python3 -c 'import json; print(json.load(open("release-manifest.json"))["version"])')-$(python3 -c 'import json; print(json.load(open("release-manifest.json"))["build_inputs"]["octacity_revision"][:12])')"
```

Install every release into a previously unused versioned directory. Validate
the proxy configuration before switching the stable `current` symlink with a
single same-filesystem rename:

```shell
RELEASE_DIR="/srv/octacity-console/releases/$RELEASE_ID"
test ! -e "$RELEASE_DIR"
sudo install -d -m 0755 "$RELEASE_DIR" /etc/nginx/octacity-console
sudo cp "$STATIC_SOURCE/index.html" "$RELEASE_DIR/index.html"
sudo cp -R "$STATIC_SOURCE/assets" "$RELEASE_DIR/assets"
sudo install -m 0644 "$NGINX_SOURCE/cache-map.conf" \
  "$NGINX_SOURCE/routes.conf" \
  "$NGINX_SOURCE/security-headers.conf" \
  /etc/nginx/octacity-console/
sudo install -m 0644 "$NGINX_SOURCE/nginx.conf" /etc/nginx/nginx.conf
sudo nginx -t
sudo ln -sfn "releases/$RELEASE_ID" /srv/octacity-console/.current-next
sudo mv -Tf /srv/octacity-console/.current-next /srv/octacity-console/current
sudo nginx -s reload
```

The source-build example reads `ui/dist` directly because that is also the
input to release packaging. Release metadata may remain in the private staging
directory. Never copy new files into an existing release directory.

Run the proxy and server under separately constrained service identities.
Certificate and private-key ownership, rotation, process supervision, firewall
policy, and access-log retention remain deployment responsibilities. Never put
certificate keys in the static root or console archive.

## Routing and fallback contract

The proxy applies these mutually exclusive rules:

| Request                                              | Result                                                      |
| ---------------------------------------------------- | ----------------------------------------------------------- |
| `/api/v1` and `/api/v1/*`                            | Proxied to management, including upstream 4xx/5xx responses |
| `/health` and `/health/*`                            | Proxied to management, including upstream 4xx/5xx responses |
| Existing `/assets/<content-hashed-name>`             | Served with its registered MIME type and immutable caching  |
| Missing asset or any other missing file-like path    | Static `404`; never `index.html`                            |
| `/`, `index.html`, or an extension-free UI deep link | SPA entry point                                             |

Do not replace the exact and `^~` API/health locations with a catch-all proxy
or an error-page rewrite. In particular, upstream `404`, `429`, and `503`
responses must retain their status and body rather than becoming a successful
HTML response. File-like misses such as `/missing.js` also remain `404`, which
prevents a JavaScript request from receiving HTML with a misleading MIME type.

The fixture includes nginx's standard MIME database and defaults unknown files
to `application/octet-stream`. JavaScript and CSS therefore retain their
registered media types, while `X-Content-Type-Options: nosniff` prevents a
browser from guessing a different type.

## Cache and browser security policy

`index.html`, API responses, health responses, deep-link fallbacks, and
unhashed files receive `Cache-Control: no-store`. Only filenames under
`/assets/` with a compact eight-character content hash, or a legacy name followed
by a hash of at least eight characters, receive
`Cache-Control: public, max-age=31536000, immutable`. Never make `index.html`
immutable: it is the pointer to the current hashed asset set and must change
immediately during rollout or rollback.

Every response carries:

- a Content Security Policy that permits scripts, styles, images, and API
  connections only from the same origin, prohibits objects, workers, forms,
  inline scripts, and framing, and allows only the one dynamic explorer-width
  style attribute required by the application;
- `X-Frame-Options: DENY` as a compatibility framing defense;
- `Referrer-Policy: no-referrer`;
- `X-Content-Type-Options: nosniff`;
- a restrictive `Permissions-Policy`; and
- one-year HTTP Strict Transport Security.

Serve this origin only over HTTPS. The fixture permits TLS 1.2 and TLS 1.3.
Use a certificate trusted by operator browsers and complete certificate
rotation before retiring the previous chain. Do not enable HSTS on a shared
hostname whose other applications are not ready for HTTPS-only operation.

## Factory workbench

For a task-oriented walkthrough from prepared inputs to an exact result, start
with [Admit and follow one Work item](factory.md#admit-and-follow-one-work-item).
This workbench exposes the current advanced configuration and Artifact-based
intake. The proposed text quickstart and unified Work card are follow-up work;
they are not required controls hidden elsewhere in this interface.

Open `/factory` from the Factory activity. Its explorer lazily loads visible
Projects, Factory Configurations and Runs in bounded pages. Run links remain
stable at `/factory/:factoryRunId`; lifecycle, configuration, source, decision,
delivery and admission-time filters can be shared in the query string. Search
Factory focuses these server-supported filters. Collapse and resize preserve
loaded branches. Favorites persist only the Run kind and identity.

A Project link opens its Factory workbench. Configuration and Flow lists expose
current publications and exact immutable versions, including copied links to
versions outside the first page. History controls load at most 100 version
choices per window. Named phase-ready queues use the policy identities returned
by the configuration detail endpoint. An empty configuration collection describes
Factory as optional and keeps ordinary CI/CD available.

Draft actions become available after the Project's configuration-choice request
succeeds, including an available catalog with no visible choices. A
`capability_unavailable` response disables creation and editing, explains that
Factory authoring is unavailable on this server, and retains access to published
definitions. Retry rechecks availability. The default server binary and local
stand keep Factory disabled; enabling it requires the explicit runtime
installation described in the [server architecture](../architecture/server.md#optional-factory-runtime-installation).

Create a draft or edit an existing publication. The workbench owns one draft at a
time and discards it when selecting another resource or leaving the page. Drafts,
validation previews and confirmed intents never enter browser persistence or
query strings. New configurations start disabled. New Flows contain no invented
logical nodes and request no execution permissions; operators choose names,
contracts, resource limits and routes through the forms.

The editor covers the closed technical node grammar, typed outcomes and
terminals, bounded control repeats, nested immutable subflows, independent
Context/data projections, input mappings, budgets and permission choices.
Logical Flow/node names have no special meaning. Execution, model and gate
bindings come from compatible published Flow profiles and visible exact resource
choices. Missing dependencies leave a profile unavailable. The editor preserves
frozen adapter parameters and task provenance instead of asking for provider
payloads, digests, scripts or mutable model aliases. Data-schema normalization
returns a server-computed exact reference without publishing a document.

**Navigation:** open **Factory**, click the Project name in its explorer, then
**AI agents**. This catalog is scoped to the selected Project.

The Project workbench also has **AI agents** (**AI-агенты**). These are ordinary
Factory Roles with immutable profiles, separate from the enrolled CI/CD Agents
and Agent Pools. Their catalog remains available without an execution installation.
Create a custom role, then add profiles, or copy a release template into independent
role/profile identities. Name, uploaded avatar, description, ordered shared instructions, shared skill
folders and concurrency belong to the role. A profile shows its exact shared-instruction pin
and additional instructions; adopting a newer role version is explicit.
Publishing definitions does not install an execution runtime or the source that
constructs the first retained package. Native Codex assembly supplies that source
for readonly observations, with exact historical content and current integration
authorization. Other adapters require their own qualified installation. See
[installation and compilation](factory.md#role-packages-in-ordinary-build-compilation).

Upload a PNG/JPEG/WebP avatar (up to 4 MiB and 4096 × 4096 source pixels); the
browser crops/resizes it to a 96 × 96 PNG. Server publication revalidates the
bounded raster through the common preview decoder. The image is immutable role
metadata; no external image URL is fetched.

Profile Runtime/Model choices come from the authorized capability catalog. Each profile, including arbitrary names such as default/pro, pins its own
Runtime/Model; names have no implicit provider meaning. With no installed choices,
configure Factory Runtime/Model settings on the server before creating execution
profiles; agent identity, shared instructions and skill authoring remain available.
After selecting Runtime, choose a model suggestion or enter its opaque identifier
manually when the plugin permits it. Model names and parameter controls come from
the installed plugin/runtime, including per-model thinking options. Suggestions are
advisory and may be unavailable or incomplete; execution reports unsupported choices
without substituting another model. **Refresh models** explicitly updates the cached
metadata and preserves the open draft, saved profiles and existing runs. Ordinary
reads and validation do not start discovery or a model invocation. This screen does
not install runtimes or configure provider credentials. Thinking uses the installed
parameter schema, without provider-specific field names.
Environment entries, logical secret references, MCP/integrations, tools and budgets
stay within installed declarations. CLI arguments are shown as the exact approved
vector; changing it requires an installation change. Validation reports unsupported
settings before a reviewed independent profile publication.
Permission controls use the capability's separate plugin, executable, tool,
secret-profile and workload-identity sets; a tool is not offered as a plugin or
executable. Each optional grant can be removed and restored within its own set.

**Delete AI agent** in the agent card requires explicit confirmation against the
displayed role version. It removes the agent and its profiles from current choices,
including a pending stage's new manual selection. Existing Run history and exact
versions remain readable; deleting an agent does not cancel accepted Builds.
After success the card closes, the catalog refreshes and keyboard focus returns to
**Create AI agent**. Transport retry uses the same reviewed command and replay key.

For the local Factory stand, **Create profile** now offers its installed Codex
Runtime and the model catalog supplied by the plugin. Select a suggested model or
enter its identifier manually, then name and publish `default` or `pro` as separate
profiles. A fresh profile requires a model choice; it never treats a technical
contract alias as a suggested model. Catalog refresh preserves published pins.
Runtime discovery and profile creation do not dispatch Builds or LLM tasks.

**Import skill folder** stays inside the AI-agent draft. Choose one skill folder
with root `SKILL.md` (case-sensitive), or a collection folder containing several
such folders. Console lists each outermost skill folder separately; a skill owns
its full subtree, including nested examples containing `SKILL.md`. Files outside
the discovered skill folders are not uploaded. Review and confirm each skill
independently through the existing import contract. Folder names initially become
lowercase identifiers (`Skill2` becomes `skill2`); edit an identifier before import
if needed. Invalid or duplicate pending identifiers block confirmation using the
server-owned key constraints. Console explains when no `SKILL.md` is found;
selecting a corrected folder keeps the agent draft. Cancellation,
read/import failure and lost-response retry preserve the other draft fields.
A successful import selects its exact skill version in the current AI-agent draft,
preserving other selected skills. Saving the agent remains a separate reviewed publication.
Use **View skill** to inspect its retained relative files and open a bounded plain-text
preview. Markdown, HTML and scripts are shown as text. Binary/large files retain
metadata without an inline text preview. Browsing preserves all draft fields.
Import alone grants no execution compatibility: execution still uses the pinned role version and the existing retained-input and
permission boundaries. Historical profile skill additions remain readable; new
profiles use the shared agent set. Folder contents, settings and instructions never
enter navigation or browser persistence, and local edits require explicit reimport.

Reasoning stages can replace an existing static Build binding with role-backed
candidates while retaining its result contract and task provenance. Manual selection
can wait for an operator. Ordered rules use the common typed predicate grammar;
Decision API uses an installed profile-purpose policy and an explicit input mapping.
Its safe catalog metadata shows the provider/model, semantic criteria version,
rollout, calibration, baseline and probability/margin thresholds in millionths.
For each candidate, explicitly choose its **Selector answer** from the installed
finite domain. These keys are independent of profile names/IDs; remapping a
candidate preserves its selected reserve recovery. Every installed answer must
have one pinned candidate, and Flow/configuration validation rejects missing or
mismatched keys before publication when that exact policy declares the domain.
These facts are derived from the validated installed selector, not another editable
policy. Restricted catalogs omit details whose dependencies are hidden. Missing
metadata does not establish qualification. Runtime also checks the exact installed
input projection, call budget and authority before selection; publication is not
a guarantee that the capability will remain available at execution time.
Choose an explicit reserve or manual recovery, and review exact candidate pins and
failure policy before publishing. Rules and semantic criteria are never executed
by the browser.

**Override stage profiles** in manual Work admission reads the selected immutable
configuration and offers only its pinned candidates, including nested stage paths.
Omitting overrides preserves existing static/manual admission. A Run awaiting a
choice shows its exact input, eligible profiles, safe failure reason and original
deadline. Confirmation fixes the target, profile and Run version. A recorded intent
is not a consumed choice or a Build; use the existing profile-selection journal for
rule/provider/reserve history, supersession and Build links. New commands are blocked
at the deadline; a transport replay retains its original idempotency key. Stale
commands require refresh and another review.

Admission permission presets come from visible `permission_ceiling` choices with
deployment-declared `metadata.permission_declarations`. Selecting a preset only
offers bounded hosts, mounts, exact command patterns and output kinds; it does
not copy grants into the draft. Each requested value still needs an explicit
selection, and execution/node requests remain separate. A command selection also
requests its exact executable identity. Presets containing hidden or unavailable
capability/credential references are omitted from the declarations. Without a
declared preset, an existing immutable baseline supplies its own declarations;
an empty draft has none. The preset and baseline survive closing Flow settings.

Subflow selection imports the exact schemas of its published closure without
replacing the parent's existing catalogue or granting input/context access.
Native gate profiles use the server's `native_gate_policies` discovery facts;
the browser does not recognize native evaluators by their logical names. Schema
and mapping depth limits come from the generated OpenAPI `x-max-depth` contract,
and enum alternatives retain their selected string, integer, boolean or null type.

Validate the draft before review. Generated OpenAPI constraints and local graph
checks give early field feedback; server validation remains authoritative.
Normalized values, required capabilities and effective Flow permission narrowing
appear in the review area. Project, configuration, task and Agent policy may
narrow these ceilings again. Field-error buttons focus the affected control or
section without modifying the URL or unrelated draft values.

Review opens the shared confirmed-intent dialog. Confirmation publishes one
immutable version with one idempotency key and, for replacement, the discovered
current-version precondition. A historical version may supply the draft while the
precondition still names the current publication. A safe transport retry reuses
the frozen request and key. A stale baseline requires explicit refresh and a new
validation; refresh keeps the draft values. Abandoning closes the intent.
Successful publication invalidates only the owning collections, version/current
reads and audit projection. Existing Runs keep their pinned definitions.

The Factory authoring schemas load with the Factory views. The initial bundle
retains its 450 KiB limit. The complete console, including the Issue journal and
PR/MR cards and Checks/Artifacts panes, has a 1,130 KiB JavaScript and 1,216 KiB
static-output ceiling. The measured result-panel build and qualification are
recorded in [task 6.15 verification](../../openspec/changes/archive/2026-10-22-add-factory-work-card/verification-6.15.md).
The 85 KiB CSS limit and 53-file cap remain unchanged. The result panels add
20 KiB to each aggregate allowance over the review-card baseline; the architecture
test rejects an additional unplanned 16 KiB chunk. Runtime dependencies, network
and persistence boundaries and product-asset allowances remain unchanged. Generated
validation contracts omit documentation strings while OpenAPI retains them.

### Manual Work and Run investigation

Select a visible Project and **Admit Work**. Choose an enabled immutable Factory
Configuration, a versioned Repository and its permitted source selection. Task,
acceptance criteria and optional specifications are selected by name from the
Artifacts of a visible input Build. Prepare those immutable inputs through the
existing Build/Artifact workflow; the form sends their exact references and never
fetches their bodies. Specification counts and Work classification use generated
API bounds. Review shows the selected configuration identity, Repository version and exact revision
or permitted reference from the frozen request. Review freezes the selected versions and inputs; confirmation opens
the Run identity returned by the server. Discard, leaving the workbench or reloading
removes unsubmitted values. Inputs and confirmation bodies remain in memory.

A Run separates its recorded overview and budget consumption, available commands,
execution journal, Flow hierarchy and pinned configuration. Exact identities and
configuration details are disclosures. Choose a node in the pinned graph to see
its outgoing transitions and bounded repeats. Context and data connections have
separate views; the adjacent table preserves full outcomes, targets and bounds.
This is configuration, not inferred execution history. The Flow hierarchy graph
and table show relationships from loaded journal pages only. The tree groups loaded
children under their parents and routes links outside neighboring cards. Missing
parents on a bounded page are not reconstructed.

Choose a journal collection and inspect a record to open its exact safe metadata.
`diagnostic`, `diagnostic_id`, `diagnostic_after`, `flow_run_id`, `cycle_id` and `node_attempt_id` support
copied diagnostic links. Missing rows on a bounded page do not prove missing work.
Accepted completions, confirmed stops, active attempts and retry eligibility are
identified from server facts. Signals expose typed answers, purpose, mode,
fallback, exact provenance, deterministic baseline and final disposition. Their
recommendations and probabilities never become Decisions or delivery success.
Historical signal records retain their original representation; unavailable new
metadata is not reconstructed. Calls show immutable node identities and frozen
Task/Context provenance; current `active` and `retryable` flags belong to the
snapshot-backed Node Attempts projection and are absent from Calls. Unavailable
completion/stop details are labeled explicitly. Supporting diagnostic requests
retain their own loading, stale, failure and retry presentations even when another
journal collection is selected. Payloads, prompts, traces, findings,
credentials and transfer URLs have no renderer.

Cancellation, eligible retry, declared HumanGate responses and configured
escalation/delivery/promotion requests share the confirmed-intent dialog. A
HumanGate editor follows the exact pinned outcome schema; operator dispositions
follow the pinned closed binding. Delivery and promotion require a recorded
accepted candidate. Confirmation captures the Run version and exact node/cycle
and candidate context. The server rechecks authority. Transport replay retains
the same body, idempotency key and strong precondition. A stale version or state
conflict offers explicit refresh and requires a new confirmation. No command
claims a merge or manufactures a Decision. Accepted commands invalidate only the
owning Run, diagnostics, relevant Run/pool collections and audit projection;
the result links to the Run's audit journal.

Factory errors retain scoped request correlation and loaded data with explicit
stale notices. Ordinary CI/CD navigation remains available when Factory providers
fail. Keyboard confirmations contain focus, Escape abandons before submission,
and dismissal restores the invoking control. Read-only, secret-free fixtures
supply theme/language/narrow visual snapshots. Browser scenarios that type
unsubmitted content disable screenshots, videos and traces.

## Verification

Set the deployed origin and verify the route classes independently:

```shell
ORIGIN=https://console.internal.example.test
INDEX_SHA256="$(sha256sum /srv/octacity-console/current/index.html | cut -d' ' -f1)"

curl --fail --silent --show-error "$ORIGIN/builds/example" \
  | sha256sum | grep "$INDEX_SHA256"

ASSET="$(find /srv/octacity-console/current/assets -maxdepth 1 -type f -name '*.js' -print -quit)"
curl --fail --silent --show-error --head \
  "$ORIGIN/assets/$(basename "$ASSET")"

test "$(curl --silent --output /tmp/octacity-api-miss \
  --write-out '%{http_code}' "$ORIGIN/api/v1/unknown")" = 404
test "$(curl --silent --output /tmp/octacity-health-miss \
  --write-out '%{http_code}' "$ORIGIN/health/unknown")" = 404
test "$(curl --silent --output /tmp/octacity-file-miss \
  --write-out '%{http_code}' "$ORIGIN/missing.js")" = 404

! cmp -s /tmp/octacity-api-miss /srv/octacity-console/current/index.html
! cmp -s /tmp/octacity-health-miss /srv/octacity-console/current/index.html
! cmp -s /tmp/octacity-file-miss /srv/octacity-console/current/index.html

curl --fail --silent --show-error --dump-header - --output /dev/null \
  "$ORIGIN/projects/example"
```

Inspect the final command for `Cache-Control: no-store`, the declared CSP,
HSTS, framing, referrer, and `nosniff` headers. Inspect the asset response for
the correct JavaScript MIME type and immutable cache policy. Verify that the
server itself remains reachable only from the proxy host or protected proxy
network.

Browser developer tools must show relative same-origin `/api/v1` requests with
no `Cookie` or `Authorization` request header, and API responses must not add
`Access-Control-Allow-Origin` or `Access-Control-Allow-Credentials`. Active Job
event requests must retain the published bounded `after`, `limit`, and
`wait_ms` parameters; do not replace them with an unbounded polling proxy.

CI verifies the packaged—not development—console through the packaged proxy
against the matching released PostgreSQL-backed server. That slice exercises
Project and Build discovery, a lost-response idempotent mutation replay,
bounded live Job following, absence of browser credentials and CORS, and a
headless REST workflow after nginx is stopped. Treat failure of that slice as
a release blocker rather than substituting the Vite development server.

The local-stand gateway image executes the same routing snippets against a
mock management upstream. Its contract check compares deep-link output with
the real `index.html`, validates JavaScript MIME and cache headers, and proves
that API, health, and file misses do not return the SPA.

## Rollout and rollback

Stage a complete immutable release directory and validate nginx before
atomically replacing the `current` symlink. Because assets are
content-addressed, an old `index.html` can continue to use its matching old
assets during a gradual rollout.

Rollback by atomically switching `current` to the retained previous release
directory and reloading the proxy. Removing the console static route does not
remove or alter any REST workflow; headless clients continue to use the
private management API.

## Pipeline outcomes on a task

In a Flow draft, open the producing step’s **Expected result** and edit the
outcome. Use **Show on Issue** to choose a compatible built-in card or a custom
one. A custom card needs a title and a required, bounded conclusion. Review
the fields, any declared resource links, and the slot in the publication
preview, then publish and use that Flow version for new Work. Older Runs keep
their original bindings.

Open the task’s **Overview → Outcomes** to read the latest accepted conclusion
in each slot. The same slot replaces its previous card; **Open Run** shows
execution details. Triage priority, size and component are recommendations.
An unknown duplicate-search coverage means the available evidence cannot establish
coverage; **Search not verified** means no search observation was retained by the
gate. Readable resource links use the task reader’s existing permissions. This
display neither changes the task’s fields nor posts to an external provider.

## Prepare an Issue for independent delivery

The [end-to-end authoring procedure](factory-pipeline-authoring.md#prepare-canonical-issue-inputs)
starts with Project **Issue field settings**, then Issue **Properties** and
explicit document/comment material selection. Project `Administer` manages
choice catalogs and custom fields; Issue `Update` edits task values. Separate
discussion and Artifact body rights govern text preview and execution selection.
Changing a display name or creating a document grants none of these rights.

A configured triage action can apply accepted classification to the Issue;
manual preparation is also supported. Check applied values, source and freshness
in Properties, then review the consumer's exact fields/materials and optional
omissions before **Start pipeline**. A snapshot target needs no earlier triage
Run. An explicit producer-result target keeps its earlier-Run selector. The
target's input mode determines which review is valid; switching targets requires
reviewing the new input rather than carrying over a producer selection.

After start, use the selected execution in **Runs** to inspect its original
snapshot and compare it with current Issue data. Preserve the selected execution
when navigating to the assessment revision and back. A new comment, document
publication, planning edit or triage completion does not restart that Run.
See [execution review/history](../reference/issues.md#console-execution-review-and-history)
and the [stand qualification checklist](local-stand.md#qualify-issue-snapshot-delivery).

## Issue documents and exact material selection

Open an Issue's **Documents** section to create task-specific text, preview its
retained publications or publish an edited copy as another immutable version.
These publications belong to that Issue and remain absent from Project catalogs
and Factory step document selectors. **Link existing Project document** is a
separate action: it previews an authorized shared publication and preserves its
Project owner without copying or editing it.

Publishing lists the new version without selecting an input or starting a Run.
Use **Select as material**, **Replace** or **Remove** to review the complete exact
selection against the current Issue version. Review includes source kind, owner,
Artifact/comment ID and digest; the selected list retains the server's actor and
time. Existing comment selections are preserved when editing document references.
Only a separately configured pipeline input can consume these materials. Later
publications do not move existing Issue selections or admitted Run inputs.

Historical revision URLs show the original selection with writes disabled.
Explicit preview reads the pinned publication through its original owner even
when its metadata is absent from the current catalog. Missing, forbidden and
expired content remains unavailable; the Console neither substitutes a newer
publication nor creates an empty editor. Retention deadlines also disable an
expired preview's version/link action. Selected Project previews also hide text
at the source publication's deadline, including in historical Issue revisions and
when that publication is absent from the current Project catalog.

Document text stays in mounted memory, outside query-cache data, browser storage
and URLs. Document drafts survive Issue section changes and selection conflicts; leaving
the Issue or reloading discards them. Canceling publication review retains the
editor. Visiting a historical revision keeps the current document draft and
existing publication/material confirmation mounted. Historical presentation still
permits authorized document preview while the current editor is hidden, and blocks
a fresh command; returning to current data restores editing, and a pending safe
retry retains its original request/key/version. After a transport failure,
**Retry same command** keeps the original request and idempotency key. A selection conflict requires refresh and another
review using the new Issue revision. Publication byte limits and the material
count ceiling come from generated OpenAPI constraints.

A new explicit shared-document read clears its previous preview/link receipt
before fetching text. If that read fails, linking stays unavailable until another
successful explicit read. Shared publication reads run one at a time; the picker
cannot switch or collapse until its active read succeeds or fails. Removing a
selected reference during its preview does not block later document previews.
If another edit removes the material being replaced,
replacement is blocked with an explanation. Cancel replacement and review a new
selection against current data; the Console does not silently save an unchanged
reference set as a successful replacement.

The shared editor reuses Project document Markdown rendering and keyboard
controls. The aggregate JavaScript/static budgets gain 8 KiB for this workspace, reaching
1,576/1,664 KiB respectively; the 450 KiB entry, CSS and file-count ceilings are unchanged. Boundary tests reject
an additional KiB near the aggregate ceilings. EN/RU and 390/1280 px qualification,
Red/Green evidence and environment limits are recorded in
[task 6.9 verification](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-6.9.md).

Exact eligibility reads for Run close actions use the existing action endpoint
when the bounded Run summary omits the selected gate. Recorded decisions remain
disabled through reconciliation and after reopening the Run. Only the selected
attempt's response controls are disabled: the node selector remains available
for other active or retryable steps, and returning to a recorded attempt never
re-enables its response. Late responses to old HumanGates also remain readable
after PostgreSQL recovery: an old execution deadline does not invalidate a human
decision that the server has accepted. An already recorded close request resumes
reconciliation after the server is updated, without a second operator command.
The aggregate
JavaScript/static ceilings gain 1 KiB for this behavior, reaching 1,667/1,754 KiB.
The measured bundle is 1,706,384 JavaScript bytes and 1,795,934 static bytes;
the entry, CSS and file-count ceilings are unchanged. Boundary tests continue
to reject an additional KiB near the aggregate ceilings.

### Comment materials in Activity

Use **Include comment … as Issue material** or **Remove comment … from Issue
materials** next to the exact root comment or reply. This opens the same complete
material-selection review with source owner/ID/digest and the current Issue
version. Other comment/document selections are preserved. Posting a comment,
mentioning an agent or writing approval-like text does not select input, include a
thread, start execution or answer a gate. A pipeline still declares which
materials and per-step projections it consumes.

**Read comment** remains a separate authorized plain-text read. Preview checks
its returned owner/ID/digest/size against the opened source. A failed body refresh
hides previously opened text. Missing or forbidden text stays unavailable;
removing an existing reference does not require reading
that text and does not delete it. The generated 32-entry selection ceiling blocks
an extra inclusion while leaving removal available.

A selection conflict requires refresh and another review; the unposted discussion
draft is retained during that refresh. Transport retry keeps the frozen reference
set, original Issue version and idempotency key. Discussion drafts are discarded
when changing sections, leaving the Issue or reloading, under the existing
comment-form lifecycle. Neither selection review nor generic notifications copy
the comment body. EN/RU keyboard and 390/1280 px checks are recorded in
[task 6.10 verification](../../openspec/changes/archive/2026-12-10-add-issue-classification-snapshots/verification-6.10.md).

## Legacy tasks and unavailable requirements

A migrated task keeps its human key and original execution identity. **Runs**
separates reviewed execution requests from **Legacy Artifact executions**, which
have no invented request or requirements revision. Selecting original Work is
retained in the card URL while switching sections. The original Run link opens
its existing diagnostics/log/control surface. A Run's **Open task** link is
shown only with independently authorized association metadata; pending/hidden
association is explicitly unavailable.

The same stage/Job hierarchy, original event stream and Results/Checks/Artifacts
views also accept selected Artifact Work without an execution request. Selecting
a reviewed request clears the previous Work selection and its event/result detail.
If legacy history changes between pages, **First page** remains available after
the cursor conflict; retrying the stale cursor is not the only recovery option.

Expired or never-retained requirements use localized unavailable text in both
current and historical views. This does not remove original execution history,
renew Artifact retention or make a new empty draft. A later explicit edit creates
a new revision. Content retention/holds are administrative REST operations,
separate from ordinary task editing; see [Issue lifetime](../reference/issues.md#collaboration-content-lifetime).

The PostgreSQL/browser pilots use the same generated clients with a real runtime,
not fixture responses. Their disposable service requirements and exact commands
are recorded in [section 8 verification](../../openspec/changes/archive/2026-10-22-add-factory-work-card/verification-8.md).

## Commands in Agent activity

The private Job activity reader displays a reported command next to its translated
start/completion/failure status, both in the retained history and the latest-status
card. Multi-line shell commands retain their line breaks. Command text is plain
text, never executable HTML or an operator action. An older event, a silent step,
or a completion without reported invocation text keeps the generic status; the
console does not reconstruct a command from stdout or model prose.

The Codex adapter supplies the already sanitized invocation in `progress.message`
with a retained `message_id` alongside the typed `progress.observation`. The
public observation remains limited to operation identity, time and outcome. The
command is private execution content: it is not a verification fact and is not
forwarded into developer context, Issue facts or public operation projections.
The existing secret-variable and Agent private-file redactors apply. Unknown
secrets cannot be identified automatically; configure sensitive values through
secret bindings rather than hard-coding them into scripts. Oversized invocations
are UTF-8 bounded at 64 KiB with an explicit truncation marker.

The stand pins published Octa v0.11.4. Its v6 event stream retains sanitized command
text and adds typed Codex failure causes. Rebuild the stand to install the pinned
runner and adapter together; no local plugin replacement is required. New Runs
use the updated implementation. Already admitted Runs keep their original runtime,
and history produced by Octa v0.10.0 retains its generic command boundaries: a
rebuild cannot recover invocation text that those events never contained.

Verification for this change used the existing native-process, private Job-event
and rendered-console boundaries. Red/Green was observed for the Codex command
text, the UI history/latest card, duplicate-start removal and silent-step public
boundary preservation. The native fixture includes a secret token and multiline
invocation; the public projection test includes a protected-test-source canary.

```sh
# octa/, Rust 1.100; command text and duplicate-start Red -> Green
cargo +1.100.0 test --locked -p octa_plugin_codex --test plugin_manager command_activity_retains_sanitized_invocations_without_expanding_public_facts
# octa/, silent boundary Red -> Green
cargo +1.100.0 test --locked -p octa-executor --lib silent_commands_retain_public_boundaries_without_private_invocation_text
# OctaCity/ui/, Node 24; rendered command Red -> Green
node node_modules/vitest/vitest.mjs run src/shared/AgentActivity.test.tsx
```

The regression groups passed: 28 plugin-process tests (one unrelated native-Codex
qualification test remains explicitly ignored), 11 normalizer tests, six runtime
output tests, 17 console/activity tests and the private/public projection test.
UI type checking, lint, production build and bundle-budget checks also passed.
No stand pipeline was launched or replaced for this verification.

## Execution limits and actual consumption

The execution-failure resource table shows frozen allocations, not measurements.
If every requested value equals its admitted value, it has one **Limit** column.
If any value differs, it compares **Requested** with a neutral **Limit** column.
Each differing row labels its value **Allowed** for an admitted allocation or
**Available** for a pre-Build capacity refusal. That choice uses only the sources
of the same row: an artifact-capacity refusal does not relabel admitted memory
or elapsed-time limits. It does not depend on row order. Unchanged rows still
show their value only once across the two numeric columns. Limiting-setting
names and repair links retain the exact published source. Refused capacity has
not been granted to an execution. An absent historical limit remains
unavailable, rather than becoming zero.

**Actual Run consumption** is a separate region outside the failure notice. It
shows the existing recorded attempts, tokens, cost, elapsed time and result bytes
against the admitted budget for the whole Run. These are Run accounting totals,
not one step's CPU, memory or disk measurements. Active steps may not be included
until consumption is reported; the console does not treat a requested ceiling
as usage. Known zero usage is displayed as zero. Incomplete or unpriced usage
remains **Unknown**, with its known subtotal when available.

The regression tests exercised the rendered table with equal, narrowed, mixed
and zero allocations, existing pre-Build refusal/repair links, and independent
Run consumption with both complete and incomplete accounting. The first table
and consumption-region assertions failed before implementation and passed after:

```sh
# ui/, Node 24
node node_modules/vitest/vitest.mjs run src/shared/FactoryExecutionFailureDetails.test.tsx src/shared/FactoryRunSummary.test.tsx
node --test scripts/verify-architecture.test.mjs
```

The initial production build for this display contained 1,707,155 JavaScript bytes and 1,796,705
static bytes. The aggregate JS/static ceilings gain 1 KiB for this display,
reaching 1,668/1,755 KiB; entry, CSS and asset-count ceilings stay unchanged.
The production-budget regression failed at the old ceilings and passes with
these bounded allowances. No dependency, API or Agent protocol changes are
needed. No stand pipeline is launched by these tests.

The row-specific label regression combines an access-profile memory narrowing
(8 GiB requested, 4 GiB allowed), a Build Configuration artifact refusal
(5 requested, 4 available), and an unchanged CPU allocation. Both forward and
reversed order failed before the correction and passed after it. The assertions
also retain the independent access-profile and executor repair links and ensure
the unchanged allocation appears only once:

```sh
# ui/, Node 24; row-label regression: Red -> Green
node node_modules/vitest/vitest.mjs run src/shared/FactoryExecutionFailureDetails.test.tsx -t 'labels granted and refused capacity per row'
```


### Measured execution budget overruns

A stopped step whose verified consumption exceeded its execution budget shows
the resource, recorded consumption and frozen limit in the failure notice. For
example, Coder consuming 3200093 tokens against 3000000 reports that specific
excess rather than a generic execution failure. The step diagnostic link opens
the affected attempt. Increase the step budget and any limiting role profile
before starting a new execution; an admitted Run keeps its original allowance.
The separate **Actual Run consumption** region still contains the whole Run's
accounting totals, not the failed step's counters.

`execution_failure.budget_exceeded` is optional and contains only `resource`,
`actual` and `limit`. Its resource comparison is shared with budget enforcement.
Run details derive it from persisted stop consumption and the exact saved Build
intent budget (including a narrower selected profile), or the retained node
budget when no Build intent exists. It does not consult the current catalog,
re-run the agent, change historical journal bytes, or expose prompts, commands,
secrets or protected test source. Old stopped Runs with this evidence receive the
same explanation after recovery. Unknown monetary totals contribute only their
known subtotal; unavailable counters are not fabricated.

Regression coverage includes the installer budget and additive profile upgrade,
measured overrun enforcement, canonical stop-byte restoration and owner restart,
the optional OpenAPI contract, and Run-details JSON rendered as a concrete token
failure in the console.

The production build with the budget explanation measures 1707636 JavaScript
bytes and 1797186 total static bytes. JavaScript, entry, CSS and asset-count
ceilings remain unchanged. The static ceiling increases by 1 KiB to 1798144;
the measured production fixture failed before this bounded adjustment and
passes after it, while the independent extra-KiB overflow still fails.

Workspace-capacity and execution-timeout explanations measure 1708876 JavaScript
bytes and 1798426 static bytes. Their reviewed aggregate allowance adds 1 KiB,
reaching 1709568/1799168 bytes; entry, CSS and asset-count ceilings stay unchanged.
The production-bundle regression failed before this adjustment and passes after
it. The measured fixture also verifies that an extra unplanned KiB near both
ceilings is rejected.


### Public checks during code review

A Delivery review environment failure ends as **blocked**. The Run outcome
notice displays the retained closed preparation reason, such as an unavailable
dependency, rather than requesting human approval of an unverified check. That
reason survives a Run-details reload. A public code/type/lint/assertion failure
returns to development with the public command, exit code and bounded diagnostic
in the existing feedback artifact; a human cannot turn the failed public check
into a passing review. The protected test source remains private.

The Run's pinned Flow must contain the current `review_environment_gate`. An
older Flow going directly from `review` to `code_review_gate` keeps its old
routing until a reviewed replacement Flow/Configuration is published; profile
dependency updates alone do not add missing graph steps.
