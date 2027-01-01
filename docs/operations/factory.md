# Operating optional Dark Factory

Ordinary CI/CD is the default deployment mode. Factory adds Work admission and
an immutable Flow owner over ordinary Builds; it does not install a second Job
executor. Use this guide alongside [server operations](server.md),
[Agent operations](agent.md), and the [local stand](local-stand.md).

The separate [OpenAI Decisions shadow guide](openai-decisions-shadow.md)
describes the optional adapter, private installation files and deferred live
experiment. Installing it does not enable Factory or qualify a model.

## Choose and observe the mode

| Observation | Meaning | Operator action |
| --- | --- | --- |
| `/health/ready` succeeds and `/health/factory` reports `disabled` | Ordinary CI/CD is available; no Factory owner is installed | Use ordinary Builds, or deliberately prepare an opt-in installation |
| Both readiness scopes succeed | Shared dependencies and installed Factory capabilities are healthy | Check the exact Configuration and qualified Agent inventory before admitting Work |
| Ordinary readiness succeeds; Factory reports `unavailable` | An optional Factory worker or installed capability is degraded | Investigate that capability; keep ordinary CI/CD available |
| Shared readiness fails | A required shared dependency is unsafe for mutations | Follow the server incident runbook before admitting either mode |

Health is an observation, not a permission grant or capacity reservation. A
healthy model endpoint does not qualify an Agent/backend, validate a Flow, or
prove that a candidate passed required verification.

Configuration readiness qualifies each selected worker against its ordinary
Build source mode. An explicit `source_free_v1` Build has no checkout Repository
or Repository pins; this alone must not produce `repository_binding_unavailable`.
Repository-backed Builds still require the exact selected Repository and matching
configuration pins. The readiness request continues to identify its selected
Repository, even when a worker needs no checkout. Both modes still require a
compatible Pipeline, execution policy, qualified online Agent and accepting pool.
A compatible Agent observation does not prove model authentication or native
write authority; unobserved capabilities remain `unknown`.

## Prepare an explicit installation

The server requires an operator-owned `factory_profiles_file` or an explicit
trusted runtime installer, together with bounded `[factory]` worker settings.
Install only exact profiles and capabilities needed by the published Flow.
Unknown configuration, invalid bindings and missing required authority fail
validation. An installation timeout can leave Factory unavailable while ordinary
server startup continues; recovering missing installation material in that
initial state requires a server restart.

The [runtime installation contract](../architecture/server.md#optional-factory-runtime-installation)
defines the profile catalogue and composition boundaries. The
[local-stand procedure](local-stand.md#optional-factory-installation) shows the
supported private-file inputs. Server-side Signal connectors use a separate
private catalogue and credential file. Never put a provider key, private URL,
raw provider payload or mutable model alias into a Flow or management command.

### Project launch policies and access profiles

In a Project, open **Factory settings** to review **Launch policies** and
**Access profiles**. A launch policy controls two kinds of admission.

- **Manual** covers explicit Work and Issue execution requests, including
  requests for Issues imported from GitHub.
- **Automatic Source** covers admission by an enabled, authorized Source.
  Preview shows which tasks match the Source filters. Publish an enabled
  Source separately to start automatic intake.

Clear both launch options to deny new admission for Configurations that pin
that version. A denied request creates no Work, Run or Build. Source progress
reports policy denial separately from transient provider failures.

An access profile sets the maximum authority a Configuration can use. Review
its tool, executable, command, filesystem and network grants, and resource
and output limits. A step's effective access also depends on its Flow, step
request, AI-agent profile, Runtime, installed Server authority and Agent
backend. Attach documents and code to individual steps in their own settings.
Install and authorize MCP connections and secret references separately.
Review **Effective constraints** before publishing a Configuration.

Configuration validation and Work/Issue admission also check that this exact
access-profile revision preserves the selected executor's requested plugin,
executable and command authority. A conflict reports the step, profile name and
version, and the exact denied dependency. In the validation report, select
**Access profile** to open that Configuration field. The request is rejected
before admitting Work/Run; validation never adds permissions or selects a newer
policy version automatically.

For a retained Run admitted before this check, the coordinator stops an
undispatched operation with a persisted access conflict. Run details show
**Execution blocked**, the pinned policy/dependency, and **Review configuration
access profile**. Already linked Builds keep their execution observation and
cancellation path. After reviewing and publishing the intended Configuration,
cancel the old blocked Run to release its slot and launch a new request yourself.
The frozen Run is not repinned to current Project defaults.

**Update pipeline dependencies** also reconciles auxiliary plugin grants from
the selected command/profile declaration. It removes a superseded plugin
reference from the updated step and enclosing execution/admission requests when
no remaining consumer needs it. For example, adopting a command that declares
`codex 0.10.0` no longer carries its unused `codex 0.9.0` grant forward merely
because the command's primary plugin is `shell`. Exact references come from the
selected declaration; no plugin name or version is special-cased.
The preview can repair this residue even when the command contract and step
request are already current and only the enclosing execution request, admission
request, or both still contain the old reference. Each request replaces only its
existing superseded grants; a manually omitted grant is not added to another
request. A revision requested by a sibling step is not treated as stale in an
enclosing request. Cleaning a redundant grant from one step therefore does not
restore its omitted revision in execution/admission permissions. When each step
and enclosing request already has the intended references, no repair is offered.
When several steps replace one shared revision, execution/admission replacements
are calculated after all selected step requests have been repaired. A sibling's
own obsolete grant therefore cannot suppress the shared replacement. Required
revisions are retained based on the completed proposal, independently of step
order or whether the steps share a command contract.
Such a permission-only repair keeps executor bindings, command arguments,
paths, network/secret requests and numeric limits unchanged. Review and apply the
proposal, then publish the new Flow and select it in a new Configuration version.
The update action itself does not publish definitions or start a Run.

The deployment initializes the Project through the authorized
`POST /api/v1/projects/{project_id}/factory-policies/provision` management
command. It creates a Standard launch policy that allows both admission modes.
Standard access copies the exact reviewed installed ceiling named in
`designated_access` by identity, version and digest. Without a qualified
designation, Standard has no execution grants. Review the Server installation
before adding grants or choosing a usable Project default. The command also
accepts a bounded `legacy_references` list for exact compatibility backfill.
Provisioning retains existing operator edits and selected defaults.

An installed legacy launch marker maps to the exact initial Standard launch
version because both admit the same origins. Previously imported launch
versions remain available through their exact references. The catalog omits
an equivalent imported first version when the current Standard offers the
same rules and the imported version is not the selected default.

Publish a new policy version, then choose **Use as Project default** to select
it for future Configuration drafts. For an existing pipeline, open a
Configuration replacement draft, select the intended policy version, validate
and publish. **View / Edit** opens policy settings while keeping the draft.
Explicitly adopt the new version on return. Published Configurations and
accepted Runs retain their exact references. Current installation revocation
can still block a retained invocation. See
[upgrading a retained Factory stand](local-stand.md#upgrade-a-retained-factory-stand).
The [native policy qualification](#qualify-project-policies-with-the-native-agent)
uses disposable services and finite peers.

#### Qualify Project policies with the native Agent

On Apple Silicon, stage matching macOS ARM64 Server and Agent packages,
the Console bundle and compatible Linux ARM64 Octa. Include the local-stand
Codex fixture in the Agent package. Use the qualified Microsandbox installation
and repaired guest agent from the local-stand inputs. Provide Docker and OpenSSL
for the finite CLI launcher and peer certificates.

Start disposable PostgreSQL and MinIO. Use a fresh database for each invocation
because the fixture registers a fixed stand Agent identity. Create the
`octacity-artifacts` bucket and give the fixture's S3 user `octacity` with
password `octacity-secret` read/write access in that disposable MinIO.

Set the following variables with absolute paths and the disposable endpoints.
Create the evidence, work and state directories before running.

| Variables | Values |
| --- | --- |
| `OCTACITY_RELEASE_SERVER_ROOT`, `OCTACITY_RELEASE_AGENT_ROOT`, `OCTACITY_RELEASE_CONSOLE_ROOT` | Verified extracted Server, Agent and Console package roots |
| `OCTACITY_CONTRACT_OCTA_RELEASE_ROOT` | Verified Linux ARM64 Octa package root |
| `OCTACITY_RELEASE_GITHUB_BINARY`, `OCTACITY_RELEASE_NGINX`, `OCTACITY_RELEASE_NGINX_MIME`, `OCTACITY_CONTRACT_GIT_EXECUTABLE` | Host GitHub adapter, nginx, its MIME table and Git |
| `OCTACITY_POSTGRES_URL`, `OCTACITY_MINIO_ENDPOINT` | Disposable database URL and object endpoint |
| `OCTACITY_RELEASE_BACKEND`, `OCTACITY_CONTRACT_MICROSANDBOX_ENVIRONMENT_IDENTITY` | `microsandbox` and an isolated test environment name |
| `OCTACITY_CONTRACT_MICROSANDBOX_EXECUTABLE`, `OCTACITY_CONTRACT_MICROSANDBOX_LIBKRUNFW`, `MSB_AGENTD_PATH` | Qualified `msb`, firmware and repaired guest agent |
| `OCTACITY_CONTRACT_MICROSANDBOX_WORK_ROOT`, `OCTACITY_CONTRACT_MICROSANDBOX_STATE_ROOT`, `OCTACITY_CONTRACT_WORKSPACE_BYTES` | Private disposable work and state directories and the workspace size in bytes, for example `1073741824` |
| `OCTACITY_CONTRACT_MICROSANDBOX_IMAGE`, `OCTACITY_FACTORY_PILOT_IMAGE_ARCHIVE` | Exact digest-pinned image reference and its matching archive |
| `OCTACITY_FACTORY_MCP_POLICY_HELPER` | Built `octacity-release-harness` executable for rendering Job policy |
| `OCTACITY_FACTORY_PILOT_CLI`, `OCTACITY_TEST_GITHUB_MCP_GUEST` | Reviewed Linux ARM64 native Codex CLI and GitHub MCP executables |
| `OCTACITY_RELEASE_EVIDENCE_DIR` | Private directory for logs and JSON results |

Run from the repository root.

```sh
OCTACITY_TEST_PACKAGED_TRIAGE=1 python3 -m unittest -v \
  tools.tests.test_factory_triage_pipeline.PackagedTriagePipelineTests.test_project_policies_survive_agent_execution_and_server_restart
```

The fixture starts its own Server, gateway, ordinary Agent, and finite GitHub
and model peers. Inspect `source-*/triage-project-policies.json` under the evidence
directory for the retained policy references, accepted operation count and
results. The companion `triage-guest-process-limits.json` records the kernel
limit observed by the native model launcher after its attempt to raise that
limit was rejected.

### Explicit local Issue status actions

The ordinary file installer accepts an optional `issue_status_actions` array:

```json
{
  "issue_status_actions": [{
    "identity": {"identity": "issue-action", "version": "v1", "digest": "<exact-installed-capability-sha256>"},
    "principal": "<verified-installation-owner>"
  }]
}
```

This is part of the existing private Factory catalogue alongside its `version`,
`projects` and `codex` entries. Select the same validated principal as protected
integration ingress when acting on imported tasks. Attribution is operator-owned;
Flow parameters and model output cannot choose it. Exact identity registration
installs the existing `transition_issue` executor and shared authorized Issue
transition command. It installs no provider or credentials.

A published Flow selects that exact capability and pins the workflow, transition
and declared outcome. The workflow must permit pipeline origin. The Work/Run must
also have an explicitly reviewed Issue execution association with its original
requirements revision. Automatic Source association alone does not grant that
review. Native reporting additionally requires a separately reviewed push mapping
and current writer authority; avoid overlapping Issue and Work Reporter producers
for the same status effect.

See [Source runtime qualification](../testing/source-runtime.md) for the packaged
procedure, evidence and separate model/Agent boundaries.

Keep authoring, implementation, protected validation, review, verification,
delivery and promotion profiles independently scoped. Install the pinned Codex
and task/source plugins, exact question/model identities, read-only inputs,
permission ceilings, original deadlines and resource/output limits. A role name
does not create authority: the installed compiler, profile, local Agent policy
and backend must all agree. Delivery and promotion credentials must not enter
implementation, protected-test authoring or ordinary source reads.

### Explicit local Issue classification actions

The Factory editor reuses the current Project field catalog. In a reasoning
step's result, choose **Reuse Project classification fields**, select the
targets and apply their contracts. Their types and choice IDs come from the
server; required/optional flags remain editable in the ordinary result editor.
Built-in priority/component/type/size and semantic classification bindings
remain distinct from ordinary Project properties.

Connect that accepted result to a trusted action and enable **Apply
classification to Issue**. Choose the Project targets and **Use Project
classification**. The action pins the catalog version and selected target mask,
projects only those fields, and preserves declared `assessment_inputs` from the
accepted result. It does not require size labels. Publication reviews the exact
selected targets and their catalog version. Use **Review required access** to
review the plugin permission separately; selecting fields grants no permissions.

The label-based mapping below remains available as **Legacy priority and size
labels** when the installed writer advertises labels. Existing legacy steps
retain their selected mode.

The ordinary `tools/factory-stand` installation supplies this local writer and
its explicit permission in the installer-owned **Triage** access profile. Restart
with the same root to upgrade the installation; effects remain disabled until
configured in a Flow. Customized access policies require their own review.

For a custom installation, the private Factory catalogue accepts an optional `issue_classification_actions`
array. Each entry uses the same exact `identity` and verified `principal` fields
as a local status action. A Flow selects the installed capability and declares
`apply_issue_classification` as a trusted action. Its parameters identify the
accepted `source_node` and `source_outcome`, the receipt `outcome`, a stable
`policy` key, and `size_labels` mapping assessment keys to active Project label
IDs. Project the selected `priority` and `size` fields from that accepted outcome
into the action input. Publication checks that the projection preserves those
fields from the accepted payload and that the output accepts the operation
digest. Console uses the canonical receipt schema and byte allowance returned by
the server.

For Console authoring, add `issue_classification` to the metadata of the
writer's `node_capability` reference in the Project entry of the same catalogue.
Set `policy` to the stable ownership key and `size_labels` to the map of accepted
size keys to active Issue label IDs, for example `{"small":"size_small"}`.
One Project mapping can be reused by multiple Flows. Create the labels in the
Project's Issue properties before enabling the action.

Connect the accepted assessment outcome to a trusted action step. In that step,
enable **Apply classification to Issue** and review **Use Project classification**.
Connect the resulting **applied** outcome to its next step or terminal. Use
**Review required access** to review the plugin request. The publication review
shows the priority range and the current names of the mapped Project labels.
Display-only Issue cards can be configured directly on the producing outcome.
Turning the switch off removes the dedicated write step from the draft and
reconnects a single continuation. If another step consumes the receipt or the
route is ambiguous, resolve those dependencies in the graph first.

The file-based writer principal must match the verified management principal
configured in `[integration_management]`. The server uses that management
policy to check write access to the Project and Issue. The Factory catalogue
declares the writer identity and mapping. The writer holds the current Run
claim through the transaction and checks its deadline before committing.
The exact Work association and the original reviewed Issue revision constrain
the effect. A successful action applies the selected fields in one Issue
revision. Unknown or omitted values leave their fields alone. A subsequent
action can replace a size label that the same policy added, provided the label
was retained continuously. Local classification leaves Work scheduling and
provider delivery independent.

The Issue Overview matches the recorded local result to the exact accepted
triage outcome. A confirmed assignment shows the applied priority or size
label and indicates if either value has since changed. A conflicting action
leaves the accepted assessment visible as a recommendation.

### Issue snapshot input authoring

In the Flow editor, choose **Configure Issue snapshot**. Select built-in Issue
fields, ordinary Project properties or classification bindings from the same
server-owned catalog used by result authoring. Each selection has an editable
input alias and an explicit **Required** flag; an absent optional value stays
absent. Empty choice catalogs cannot supply a required field.

Materials are off by default. **Include explicitly selected Issue materials**
publishes a `selected` material policy with explicit entry and UTF-8 byte limits
and optional/required status. It consumes the Issue's separately selected exact
references at preparation, never the whole discussion or an inferred latest
document. Posting or publishing content does not select it for input.

In **Issue input for each step**, explicitly select each step's fields/materials.
Other steps receive none of that snapshot through their ordinary input binding.
The editor reuses equivalent registered schemas or normalizes new shapes through
the existing API and blocks oversized optional subset mappings. A complete
snapshot projection uses a direct Incoming input without expanding optional
fields. Publication review lists the
catalog version, required/optional aliases, material bounds and step projections;
step access remains reviewed separately. Preview composes Incoming source paths
with mapping pointers, including mappings that forward the whole source map.
Conditions that only inspect field presence appear separately as **Presence
checks**, without claiming the field value is forwarded. Opening a published
Flow preserves its complete snapshot contract in the draft.

If a selected property is retired or a classification binding disappears from
the current Project catalog, its old input alias and source remain visible as
unavailable. **Remove unavailable field** is an explicit local draft change: it
removes that selection and its step projections. Apply remains blocked until all
unavailable selections are reconciled. No field is silently omitted or rebound.

Snapshot settings belong to the pipeline draft on which the form was opened.
Changing that draft, including renaming, adding or removing a step, disables
**Use Issue snapshot** and explains how to reopen the settings. Cancel only the
snapshot form: the pipeline edits and existing bindings remain intact. Reopening
restores projections for the current step names; old names cannot count as active
consumers.

**Incoming pipeline completion** in pipeline settings remains the exact
producer-result alternative, including historical Flow versions. Competing
contracts and advanced bindings require explicit resolution; the editor changes
only inputs whose source, target shape and mapping it can round-trip. This also
recognizes generated optional guards after server-side field-order normalization.
**Remove Issue snapshot** removes only recognized exclusive snapshot inputs and
retains unrelated record bindings and registered schemas. Replaced input schemas
are retired only when no remaining root or reachable pinned-subflow contract
references them. Definition identity, version and digest determine reachability,
including nested closures. Missing exact child definitions or a partial explorer
page cause conservative retention; schema cleanup does not infer non-use from
unavailable metadata. Repeatedly
applying unchanged settings does not grow the schema catalog. Advanced admission,
evidence and exact-reference policies are preserved and can be maintained through
the management API rather than being replaced by the selected-material form.

Changing the producer, outcome or installed writer during classification schema
normalization invalidates that attempt. The author must apply the current
selection again; a late response cannot install the previously captured source.

`GET /api/v1/projects/{project_id}/factory-authoring-capabilities` exposes optional
`issue_fields`: an independently authorized catalog version, supported local
classification mask and individual field shapes. Discovery reads no Issue body
or producing Run and does not require an installed classification writer.
Individual contracts remain selectable when their combined preview would exceed
one Flow schema's size limit. OpenAPI owns mapping/input byte limits as well as
field, depth and collection bounds. The editor uses the OpenAPI RFC 6901 pointer
contract for source paths, alternate-input conditions, mappings and Context
selectors. These pointers share the same 256 UTF-8 byte limit. Renaming a step
or result updates its references in ordinary and conditional record sources.

### Project AI-agent compatibility declarations

An optional `role_profiles` map inside each `factory_profiles_file` Project entry
attaches authoring compatibility to existing `node_capability` aliases. Each alias
must already name the exact runtime executable, and its ordinary Build configuration
must belong to that same Project. Existing files omit this map and keep their
previous behavior. Programmatic installers use the same
`FactoryConfigurationChoices::with_role_profile_capability` contract.

Each declaration contains:

| Field | Content |
| --- | --- |
| `ceiling` | An ordinary complete Role Profile definition declaring the exact toolchain, approved argv, skills, MCP/integration bindings, credential purpose, permission and budget ceilings |
| `parameters` | An existing content-addressed `FlowDataSchema` declaring supported model parameters and thinking values |
| `public_environment` | A bounded map from exact environment names to `FlowDataSchema` value contracts |
| `enforcement` | The existing backend permission categories that this installation can enforce |
| `settings_support` (optional) | The shared `FactoryRuntimeSettingsSupport` contract: qualified `mcp_transports` and exact installed `mcp_executables`; no endpoints, grants or model names |

Support is attached through the same `with_runtime_settings_support` contract as
programmatic installers. Executable pins must already be installed node capabilities.
Omitting support preserves static profiles and advertises no additional Runtime
configuration authority. Model discovery remains independent of these settings.

The optional `ceiling.thinking_parameter` names the one entry in
`model_parameters` whose scalar value is safe reasoning metadata. A profile may
select that same key through its optional `thinking_parameter`; it must reference
an existing parameter and pass the installed capability check. The value remains
in `model_parameters` and participates in the ordinary profile digest. No provider
parameter name is inferred. Profiles omitting the annotation keep their existing
wire representation, digest and compatibility, and publish no thinking metadata.

Public environment values must match their declared contracts; they cannot replace
approved secret entries. Secret entries select only exact installed logical
references. The argv vector must match the installed approved vector, and requested
permissions must survive the existing local permission intersection unchanged.
These declarations install no executor and confer no execution or credential grant.
Names and instructions remain editable Project content rather than installed
compiler instructions.

In Console, the profile editor selects the installed MCP servers, Project integration
bindings and permission categories from this filtered ceiling. MCP entries identify
the integration they require; select that integration as well. Review validates the
exact selected pins through the ordinary profile contract. These checkboxes do not
register a new MCP transport or authorize a connection. When a category has no
available entries, the editor explains the missing configuration instead of showing
an empty selection frame. A deny-all Runtime displays one permission explanation
instead of zero-only controls. CLI arguments remain the installed fixed vector;
public environment fields and logical secret selections appear only when declared.

Application catalogs require visible runtime/model and Build dependencies before
visible counts and cursors. Unavailable optional skills, MCP servers, integrations
and permission selections are removed from the available ceiling, without hiding
the runtime. An MCP selection tied to an unavailable integration is removed too.
Catalogs and dedicated details share this filtered ceiling. Validation checks the
unchanged candidate against it: omitting an unavailable option is valid, while
explicitly requesting it is rejected rather than silently narrowed.
Managed resources remain in the existing Integration
Connection and Project-grant owner: active connection metadata, exact connection and
access revisions, granted resource/purpose and configured credentials are rechecked
without contacting the provider or resolving secret values. They need no duplicate
resource entries in the Factory capability catalog. General collections expose safe
metadata and tool identities; approved argv, command patterns, logical secret
locators and instructions require dedicated authorized content reads.

Role/profile and starter-template catalogs remain available without an enrolled
worker or enabled Factory execution. A normalized compatibility preview retains the
exact role and candidate digest without publishing a version, reserving a mutation
key, or starting a Build. Executable admission and dispatch still require their
ordinary installed compiler, Project and backend authority.

First-step execution bindings can be resolved without a saved Flow through
`POST /api/v1/projects/{project_id}/factory-execution-bindings/resolve`. Submit
the exact published `profile` reference, installed `capability` alias and declared
`result_outcome`. The shared installed compiler owner returns the ordinary
`build` binding with its server-derived profile task digest. Incompatible or
deleted agents and compilers without Role/Profile support cannot supply a new
binding. This read-only, no-store query grants no execution authority and performs
no publication, credential resolution or provider call; presets reuse the same
compiler binding owner.

`GET /api/v1/projects/{project_id}/factory-authoring-capabilities` returns the
common interpreter's exact deterministic policy and permitted human responses,
including producer-owned response shapes and resource requirements. These
contracts require no saved Flow. `declarative_gate_v1` identifies the bounded
`FlowGateProgram` grammar; it cannot execute arbitrary scripts. The returned
Build source modes describe current ordinary execution support, not a grant.
An unsupported source-free mode has an explicit prerequisite.

Trusted Reporter actions remain in the existing authorized TaskUpdate Source
choices. Their `action.parameters` declares the `work_status_v1` parameter form
and native requirements, alongside the exact queued receipt schema/outcome.
Use the selected connection's current effect ceiling and exact Source/Reporter
pins; a gate contract or document never grants write access. Missing action
metadata means the installed producer is unqualified for authoring, not that
parameters may be inferred from a saved node. Discovery performs no provider,
credential-value or model I/O and publishes nothing.

### Reviewed step assignments

Reasoning nodes may carry an explicit `task` instruction string or ordered
instruction entries in the ordinary Flow definition. Role/Profile instructions
remain reusable agent settings; Work payloads and reference documents remain
data. The compiler renders the reviewed assignment after the reusable and
installed technical instructions and before the labeled frozen input. It
cannot waive controlling Project rules, selected tools or execution ceilings.
The immutable Flow digest and retained Build intent bind the assignment; its
text is not stored in another prompt journal. An edit requires a new Flow
version. Existing Runs and technical retries keep their original admitted
definition, assignment and operation identity. Omission preserves historical
node/intent encoding and the existing installed instruction behavior.

### Reviewed Project documents

Project settings provide **Manage Project documents** for explicit content reads
and reviewed immutable publication. Choosing a saved document opens it; it does
not attach it to a Flow. Each common step inspector has one **Documents** list.
Select exact publications independently per step, then choose **Agent instructions**
(Policy Context) or **Reference material** (Specification Context). Publication of
a later document never repins a selected version. Missing/expired content remains
an explicit blocker. A selected Profile's named input requirements can be mapped
explicitly under **Input details**, without inventing aliases or granting access.
The Project editor opens alongside the in-memory Flow draft; returning preserves
that draft and does not attach newly published content automatically.

### Reviewed execution limits

Flow validation returns `diagnostics.constraints` with the original request,
effective authoring allowance, scope and existing limiting owners. `run_total`
and `flow_run_total` are cumulative; a `node_execution` allowance does not reset
those totals when a technical retry is permitted. Profile candidates have
separate exact-reference budget rows. Permission diagnostics retain the node
request and enclosing owners, with candidate-specific ceilings produced by
the same `execution_permissions` helper as ordinary dispatch.

Configuration validation additionally supplies its actual global Run/node WIP
and hard-budget ceilings. Flow-only validation reports those values as
`configuration_required`; it never copies the per-Run limit into a global field.
Project policy, installed runtime policy, Agent-local and backend placement checks
remain explicitly unresolved until dispatch. A declared monetary ceiling does not assert a known provider cost;
the existing API/subscription accounting and unknown-cost rules still apply.

An oversized budget is rejected with `budget_exceeds_ceiling`, the exact location,
resource, requested value, applicable maximum and enclosing owner. Definition,
admission and Configuration ceilings remain distinct. Oversized node concurrency
uses `concurrency_exceeds_ceiling` with the same numeric explanation and its
admission or Configuration WIP owner. Requests are not clamped or published.
Validation and these explanations allocate no budget and perform no
credential-value, model or provider I/O.

### Review an execution environment

Publish `environment_bindings` as part of the existing Project policy document.
Names are local to the owning Project and the chosen policy version. The binding
identifies an exact Pipeline invocation, target platform and image digest.
This example shows the policy field for a prebuilt environment with no external
dependency preparation.

```json
{
  "environment_bindings": {
    "unit-checks": {
      "version": "v1",
      "execution": { "commands": ["test"] },
      "managed_task_digest": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      "platform": { "os": "linux", "architecture": "arm64" },
      "base_image": "registry.example/toolchain@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "dependency_inputs": [],
      "allowed_sources": [],
      "limits": {
        "cpu_millis": 500,
        "memory_bytes": 536870912,
        "disk_bytes": 1073741824,
        "elapsed_millis": 60000
      }
    }
  }
}
```

Declare every dependency input as a repository-relative `path` and an exact
`source` host from `allowed_sources`. A contract with dependency inputs requires
an adapter reference with an immutable `identity`, `version` and `digest`.
Review these declarations at Project policy publication. They grant
no additional network access, credentials or command authority to the Build.

Select the binding in the Build Configuration used by the Factory Flow by supplying
`environment`, with the exact `project_policy_version` and a `nodes` map from
Pipeline node IDs to binding names. The selection below binds the Pipeline node
`test` to `unit-checks` from policy version 3.

```json
{"environment": {"project_policy_version": 3, "nodes": {"test": "unit-checks"}}}
```

The `environment` selection is supported by managed Factory Runs. Ordinary
manual, scheduled, external and internal triggers reject such configurations.
The manual Trigger API returns HTTP 400 with a message that the Build
Configuration requires a Factory Run. Use a Build Configuration without this
selection for ordinary CI/CD triggers.

The server compares the full invocation against
the pinned Pipeline node, checks the Build runtime's platform and image digest,
and enforces the Build resource limits as ceilings for preparation.

Factory admission records the selected Project policy version and the digest of
its selected contracts alongside the exact Build Configuration in the Run's
execution snapshot. This also covers deferred steps and profile alternatives.
Admission reads each exact Build selection once, including when several steps
or profile alternatives share it. It reads and validates each selected Project
policy version once per admission, including when different Builds share it.
Admission reads configuration metadata only. An installation or Project policy
update leaves the saved choices intact, including on admission replay.

Only the selected executable step reads dependency files. It uses the Build's
exact repository revision. Before reading lockfiles, preparation validates the
reviewed policy once, checks it against the Pipeline, and compares the resulting binding digest
with the Run snapshot. When the step explicitly selects a
candidate, its lockfiles are read from the exact candidate tree reconstructed
with the retained Git bundle. The VCS adapter verifies the artifact digest, the
candidate commit and its parent. A missing file, unavailable bundle or wrong
digest fails preparation. The Build never substitutes the base or current branch.

Factory retains a private input document under the existing execution publication
fence. It records the binding, exact source and file digests with up to 1 MiB of
selected lockfile bytes per Build. If publication succeeded and its acknowledgement
was lost, the same Build operation recovers the verified document without asking
Git for the files again. An explicitly empty dependency set uses the pinned
prebuilt image. Existing configurations and saved Runs keep their original bindings.

For downloaded dependencies, the built-in adapter accepts a versioned HTTPS
manifest of immutable files. Set `factory_dependency_hosts` at the root of the
server TOML to the exact package hosts approved by the operator. One dependency
input names one such host in the reviewed Project binding. Files from different
origins use separate manifests. For example, a Project can declare
`config/packages.lock.json` as a dependency input with source `packages.example`
and select the following adapter reference.

```toml
factory_dependency_hosts = ["packages.example"]
```

```json
{"identity":"https-sha256","version":"v1","digest":"cb5a86ea62925bf6d8664f99b470b0a155a38d3b093b90716b92085d12a58879"}
```

Replace the example `managed_task_digest` with the installed Build/Pipeline
catalog entry's `command.task_digest` for a Command step or
`compilation.task_digest` for a Codex step when the binding selects one managed
program. The environment uses the installed
task digest before any Role Profile derivation. Readiness and Build preparation
compare that installed digest with the environment binding before any repository
files are read. Readiness reports at most one `environment` observation per Flow
step. It retains a visible blocked result and reports `unknown` when a
candidate could not be checked and the other visible candidates were ready.
Checks for other steps continue when Agent qualification is incomplete.
Readiness reads each exact Build Configuration and Project policy version
once per request. It checks access to the Build Configuration and Pipeline
before using their facts and again before returning the report. The
remediation identifies the need to restore the dependency adapter, review source allowlists or review the
environment binding. A contract without `managed_task_digest` compares
`execution.commands` with the installed command's exact task list at readiness.
Readiness reports `dependency_invocation_unverified` when it lacks the digest or
task list required by that binding. Preparation can qualify the contract once it
has the selected tasks. Flows without environment bindings keep their existing
behavior.

The selected file uses this format. Supply each artifact's exact byte length
and lowercase SHA-256 from the approved release.

```json
{"version":1,"files":[{"name":"library.tar.gz","url":"https://packages.example/releases/library.tar.gz","size_bytes":512,"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}
```

Preparation checks the full request against both allowlists before it contacts
a package server. It uses HTTPS on port 443, with certificate validation and
without ambient proxies, redirects, URL credentials, queries or fragments. The
server verifies the received sizes and digests before publishing any package.
Before reading lockfiles, the server passes the remaining byte allowance to the
VCS adapter. For an unpublished candidate it checks the bundle's retained size before
reading it and charges it while obtaining those files. During package planning,
`memory_bytes` caps the selected raw lockfiles and declared package payloads.
For a new publication, `disk_bytes` covers the encoded receipt and any declared
package payloads. A prebuilt environment with an empty dependency set still
needs enough space for its receipt. A replay uses the published receipt and
retains its original lockfile and package accounting. Before
contacting the registry the server verifies protected input count, byte and
destination constraints, including paths used by existing Job inputs. One
Build has a 64 MiB ceiling for the dependency data. The VCS adapter's process
and temporary Git object database run under operator-owned infrastructure limits.
The deadline covers reading the reviewed inputs, loading and verifying packages,
and publishing the receipt, including for a prebuilt environment. Preparation
also limits elapsed time to its one-core work allowance. For example, 500 millicores and a 10-second allowance give this serial
adapter a 5-second window, including I/O waits. This models a time budget. Host
CPU scheduling, process memory and Git scratch quotas are set by the deployment.
The step deadline and remaining
lease may shorten this window. A portion of the lease is reserved for recording
the outcome while the worker still owns the attempt.

Each Job receives only the verified files selected for its Pipeline node under
`/octacity/protected/environment-dependencies/node-<node>-inputs/`, with filename
`pkg-<name>.bin`. The JobSpec keeps the original network and credential grants
and requires read-only protected inputs. Checks consume these files in their
existing isolated environment. The server fetcher handles immutable files and
does not execute package installers or unpack archives.

#### Node.js verification with a pinned package

For Delivery v17, install two command profiles for the same Project and exact
Build Configuration. One produces the baseline observation. The other produces
the v17 candidate verification report. Both use the same isolated runner, its
execution settings, the same protected-test author and ordered check plan.
Choose Project check names that are distinct from the author's protected
classes. Report metadata can differ between the two commands. A Node.js project
can install this plan in both commands without Rust, pnpm or Chromium.
New offline UI baselines that prepare OpenAPI use observation report v5. It
can record a source rejection before the first check starts. A published v17
Flow with a v4 baseline can still admit Runs with its original report contract.
Operators can update manual limits in its Configuration using the same pinned
Flow or select that published version again after moving to a Flow with v5.

```json
[{"class":"repository.node","argv":["node","--test","./public/contract.test.mjs"]}]
```

For `node --test` and `nodejs --test`, the verifier uses its installed Node
runtime from the pinned image and selects its own reporter. An explicit path
must resolve to the same executable. Process isolation keeps the test workers
separate from the bounded verdict channel. It reads the verdict on that channel
from test output and requires a passing test in a test worker's summary. Loading an
empty file and discovering zero tests both fail the required check, as does a
suite with every test skipped. The verifier reads option syntax from the
installed Node executable. Test selection flags still apply, including CLI
options written with underscores. The verifier also accepts V8's
`--max-old-space-size=256` option. Use setup imports or hooks inside the test
files. Options that load checkout code or configuration in the report process,
including `--test-global-setup`, `--import`, and `--require`, leave the check
indeterminate. `--test=true` uses the same verifier report
as `--test`. A missing completion report is indeterminate. Arguments after a
regular script's path are passed to that script, including `--test`. An
explicitly selected test file missing from the source is a test load failure,
including broken symlinks and paths whose parent has become a file. A symlink
from an explicit checkout path must resolve inside that checkout. The
reporter distinguishes module loading failures, missing browsers and interrupted
workers from failed test assertions.

The Build uses a reviewed Linux ARM64 Node.js verifier image with the tools
needed for check isolation. Set its `runtime.immutable_image` and the policy's
`base_image` to the same digest-qualified reference. Use the same `test`
Pipeline node and execution template in both commands. The Pipeline must contain
only that node. The baseline and
candidate programs have distinct task digests. The shared binding therefore
selects the exact command list through `execution.commands` and omits
`managed_task_digest`, as the stand installer does for its shared verifier
Build. Preset resolution, Flow publication and new Run admission verify both
commands against the selected node's contract and the installed dependency
source policy. A digest pinned to one program rejects the other command.

Add `registry.npmjs.org` to the Server's `factory_dependency_hosts`. In the
reviewed Project policy binding, use the `https-sha256` adapter and set
`allowed_sources` to `["registry.npmjs.org"]` and `dependency_inputs` to
`[{"path":"dependencies.lock.json","source":"registry.npmjs.org"}]`. Publish
the Build with networking disabled and bind its `test` node to that exact
Project policy version. Commit the reviewed manifest in the target repository.
For example, the v17 Node.js qualification used this pinned package.

```json
{
  "version": 1,
  "files": [
    {
      "name": "is-number",
      "url": "https://registry.npmjs.org/is-number/-/is-number-7.0.0.tgz",
      "size_bytes": 3730,
      "sha256": "7b75c1057198cf97696909a9bee176c9c5e9bcb5b03bf3ecef2f484defadd51e"
    }
  ]
}
```

The v17 verifier exposes only the prepared package tree to the checks through
`OCTACITY_PREPARED_DEPENDENCIES`. In this example the package is at
`$OCTACITY_PREPARED_DEPENDENCIES/node-test-inputs/pkg-is-number.bin`. If the
check requires an unpacked package, configure it to unpack the verified bytes
into private scratch. Cover every artifact the check needs in the manifest or
the pinned image. The verifier supplies the files without running `npm install`.

Resolve **Ticket delivery · Project checks · v17** with the two installed
commands. `/commands/<alias>/environment` identifies an incompatible Build
binding or source prerequisite. `/commands/<alias>/checks` identifies a
missing or incompatible mandatory plan. Review the draft, publish the Flow,
then publish a Configuration version selecting it. Keep the existing source
scope and manual limits where they apply. Readiness checks both verifier
commands against the saved Build and reviewed Project environment in the
authorized placement observation. Both verifier steps reuse the same Build
qualification and record their own command compatibility. Managed Source and automated PR rework resolve new Runs with the
same installation catalog. Retained Runs continue to use their pinned
commands and limits. Newly published v17 Flows can classify a confirmed source
rejection from OpenAPI preparation while recording the unexecuted checks as
indeterminate.
The replacement still needs fresh review and passing checks before publication.
For OctaCity's prebuilt setup, see
[Project-managed Delivery verification](local-stand.md#project-managed-delivery-verification).

#### Cache reuse and retained inputs

Command and Codex Builds reuse complete, verified package sets for the same
Project, pinned preparation contract and exact
lockfile contents. The contract identity includes the image, platform, adapter,
and reviewed policy. Builds on different commits can reuse a set when the
declared lockfiles match byte for byte. Each Build still reads its exact source
and publishes its own receipt and protected Job inputs. A hit is subject to the
current package-origin allowlist and to the Build's preparation limits.

Concurrent requests in one Server process share one download and verification.
Across replicas, a Project-scoped PostgreSQL lease coordinates a cold download.
Waiting counts toward each request's deadline. A replica waiting for a peer
can reuse a new verified copy while another fetch still owns the lease.
The database assigns publication revisions in commit order for each cache key.
After the first lookup through existing copies, a replica checks only revisions
after its latest observation. A temporarily unreadable copy stays indexed for
a later request. The fetch owner releases its lease in the transaction that
publishes the verified inputs. Reuse from cache and late publication by a
previous owner leave the current owner's lease in place. The lease deadline is
fixed before waiting on a database lock. A contender whose preparation window
expires while waiting leaves the lease available. The Server limits registry
reads to a local cutoff no later than the lease's database expiration. A stalled
download is canceled at that cutoff. PostgreSQL bounds lease acquisition queries
by their remaining budget and preserves a stricter configured timeout. When a
caller cancels acquisition, release, cache invalidation, write authorization, or
publication, the Server closes that checkout so the pool can serve other
requests. Write authorization, publication, lease release and cache invalidation
use transaction-local disconnect polling so PostgreSQL stops abandoned lock
waits and releases any Run lock. PostgreSQL builds without disconnect polling
use a bounded lock wait. Both policies preserve stricter database settings.
Retrying publication after a lost response
uses the original Build input identities. The cleanup pass uses the statement start
time as the index boundary for expired leases. The process
keeps up to 64 sets and 64 MiB of package bytes and discards the oldest completed
sets when it needs space.

After an eviction or restart, the Server pages through matching publications
owned by visible Runs in the same Project within the preparation deadline. The
index seeks to the previous page's publication revision. Existing cache hints
keep their lookup order when upgraded, and the published inputs and receipts of
saved Runs keep their original identities. The Server verifies each package
against the current Build's lockfiles. If a copy is missing a package or fails
verification, preparation continues to the next copy. A bounded background queue
removes the invalid lookup hint and releases leases from failed preparations.
The maintenance queue has its own capacity of 100 items per Server. A full
queue or database outage can delay maintenance. Subsequent requests
reverify remaining hints, and abandoned leases expire automatically. Temporary
read failures keep their hints. When no verified copy is available, the Server
uses the approved source. Successful publication records the new lookup entry
and releases its own fetch lease in the same transaction.

Each Build owns its published inputs and receipts. They remain available while
the owning Run is visible, including Runs created before durable cache lookup
was added. Run retention releases them after the Run is hidden and the
original input deadline passes. Job download grants still expire at the
original deadline. Compiler cleanup claims due inputs under the Run lock used
by publication. It replaces the payload at its final address with an empty S3
retirement marker and deletes any legacy upload staging object. The marker
prevents a late conditional PUT from restoring the payload after retirement.

Budget object storage for a protected-input publication per Build, including
on a cache hit. Package reuse saves registry transfers. The native Agent image
cache and ordinary Octa action cache have separate storage and retention rules.
Keep the Run's immutable publications and required image archives when making
room on disk. A Server restart discards the in-memory cache and still permits
reuse of the preserved verified publications. An authorization change can
block a hit even while the bytes remain available.

The S3 compiler probe uses the same configured `objects/` prefix and key layout
as publication. It creates a payload with a conditional PUT, replaces it
with the same unconditional marker write used by retirement, and requires
`PreconditionFailed` when attempting to publish the payload again. It verifies
the marker, checks DELETE on the matching probe key under `uploads/`, removes
the published probe and caches the result for the configured recheck interval.
A gateway that ignores the condition on published objects or denies deletion
under `uploads/` makes `/health/factory` unavailable. Retirement requires
deletion under `uploads/` to clean up staging left by older writers. Ordinary
artifact readiness and retained input reads use separate state. The configured S3 operation
timeout covers the full immutable log or cache response body, including any
readback required by the same write.

Compiler inputs, Project text and abandoned skill imports have independent
retention workers and bounded batches. Project workers use the ordinary
retention schedule. The compiler worker uses the Factory policy when enabled.
A failed object is deferred using the worker's claim window. Candidate selection
skips contended Run and Build rows. Before deleting Project text or skill bytes,
the worker checks the current retry time and the full file identity under the
owner and object locks. A candidate from an earlier page cannot bypass a retry
scheduled by another Server. A mismatched upload ID, size, digest, media type or
expiry denies deletion before the object store is called.
If a row becomes busy after selection or during acknowledgement, the object
remains due without making the worker unhealthy. A second worker finishing after
metadata retention skips the acknowledgement without counting another deletion.
The compiler, Project text and Project Skill workers each examine at most two
queue keys per configured object slot and resume from their own last visited
key. Claims, acknowledgements and retries use the queue that selected the
object. Each sweep keeps the due-time cutoff from its first pass, so new
due work cannot keep workers from returning to earlier skipped entries. An
empty final page also resets the cursor. An index on the Factory origin's Run
ID gives Project text cleanup direct access to linked Builds, including Builds
accepted before their execution journal entry was written.
The skill queue uses an index on its next cleanup time so each pass can seek to
due objects. Cleanup and download authorization read the immutable upload ID,
length and digest from the same file row. These fields are backfilled from
existing import documents on upgrade. A download still requires a published
import and the consuming Job's authority. The staging deadline applies to
abandoned imports. Each import is locked once per cleanup page and gets one
publication fence. Successful Project cleanup schedules a recheck for late writes.
The dependency cache maintenance task expires leases separately from Compiler
retention and Factory readiness, including when Factory is disabled. It scans
at most one configured batch of lease keys per tick, keeps the due-time cutoff
from its first page and skips renewed or contended leases. The cursor preserves
PostgreSQL timestamp precision across session date formats. The worker sends all
locked rows in one deletion statement. PostgreSQL uses a point lookup for each
tuple in the same transaction, so network latency adds a single round trip for
deletion regardless of page size.
Treat current retirement markers as part of
the storage fence and retain them in lifecycle policies and backups. For
versioned buckets, configure expiry of noncurrent versions to reclaim old
payload bytes. A worker holding an old cleanup page skips a compiler input
whose metadata another replica has already purged. Ordinary deletion requires
a recorded cleanup claim for a Project text or skill input. Quiesce older
Server writers before upgrading this path so that all replicas use the
conditional PUT. The new Server also reads and cleans up compiler inputs stored
by earlier releases.

Run details distinguish denied origins and redirects, unavailable adapters and
sources, invalid manifests, mismatched sizes or digests, interrupted downloads,
timeouts, incompatible managed tasks and exhausted resource limits. A preparation
refusal leaves the step without a Job or passing verification evidence. When the
final publication acknowledgement misses the deadline, the worker can retry the
same operation within the original step deadline. It restores the exact packages
if the commit succeeded, including when the approved registry is offline.
In an environment-bound Command or Codex Build, missing or expired publication
metadata for the selected candidate Git-bundle or capture manifest reports
unavailable content, just like missing protected bytes. An integrity mismatch
while reading or staging an object and a storage deadline during staging have
concrete preparation reasons. The VCS operation deadline includes preparing
scratch, staging the retained bundle and reading lockfiles. If it expires,
Run details report `dependency_preparation_timeout`. Before a response arrives
the host sends cancellation to the adapter, even after the adapter closes stdout.
After a response the host stops the process group directly. On Unix this group
also contains Git. The host cancels queued staging and copies the retained
bundle only after a worker starts. It keeps ownership of the temporary directory
until cleanup completes. If cleanup uses the remaining grace period, the host
returns the adapter outcome and removal continues in the background. After Git
exits, both output streams share a five-second drain budget, including on Windows
and when the adapter runs standalone. Git stderr retention is capped at 64 KiB
as it is read, and excess data is drained independently of the stdout limit.
When the drain times out or stderr exceeds the byte limit, Git failure
classification uses only complete stderr lines. It also uses a final line
without a newline if stderr reached EOF within the limit, even if stdout
remains open.
Preparation can retry a lockfile read when Git returns a
different byte count than its tree entry.
If the advertised object has a type other than commit, Git identifies a damaged
pack, or the recorded ancestry is incompatible, Run details report
`dependency_candidate_invalid` before any download or Job dispatch.
A temporary read failure for the staged bundle or a local Git object-store
failure during cloning, import or validation remains retryable on the same
operation. An unresolved thin-pack delta rejects the bundle if the clone's object
store is complete. If the clone uses a promisor remote, the missing object can still be a source availability
issue and the operation remains retryable. Replay still applies the current
source policy.

#### Diagnose a preparation refusal

Start with the exact failed step in Run details. Check `execution_failure.preparation_failure`
for Server-side preparation before Job creation. When a Job starts preparing its guest,
use `execution_failure.environment_failure` and the linked Agent activity. If the
verifier executed, inspect the baseline or candidate report for the failed class
and any verifier `preparation_failure`. Each has a different recovery path.

| Server preparation code | What to check |
| --- | --- |
| `dependency_adapter_unavailable`, `dependency_source_denied` | Compare the adapter reference, the reviewed binding's sources and the active `factory_dependency_hosts`. Check exact HTTPS origins and redirects. A cached set still requires authorization. |
| `dependency_invocation_mismatch` | Compare the installed command with the original Build's Pipeline task and reviewed binding. Publish a new reviewed configuration for a changed contract. |
| `dependency_manifest_invalid`, `dependency_candidate_invalid` | Check the lockfile at the Build's exact revision or restore the original candidate Git bundle. Verify its retained identity and ancestry. |
| `dependency_integrity_mismatch`, `dependency_download_unavailable`, `dependency_download_interrupted` | Verify the trusted object's availability, length and SHA-256. Inspect retained storage if the Build already published inputs. |
| `dependency_resource_limit`, `dependency_preparation_timeout` | Compare preparation bytes, input slots and remaining time. Check Git or object-storage latency before changing the time limit. |

Retry the saved step after restoring its exact inputs or required service if the
Run allows retry. To change authority, the toolchain or an immutable limit,
publish a reviewed version for a new Run. A lost acknowledgement can recover the
original publication while its execution window permits it. Avoid editing
registry permissions or a lockfile solely to suppress a recorded integrity error.

### Pipeline goals and process criteria

The common Flow root accepts optional `process` metadata. `goals` and `criteria`
each retain an exact managed Project `artifact` and an explicit `recipients` set
of step keys. Publish new content through the existing Project input API, then
confirm a Flow version selecting those references. The server normalizes the
process-owned `process.goals`/`process.criteria` Specification entries only for
those steps. Other documents, candidate bindings and permission ceilings remain
independent. Criteria describe this process; they do not replace an Issue author's
implementation acceptance or authorize an external effect.

Changing content means a new immutable input and reviewed Flow version. Existing
Runs keep their admitted definition and exact references. An explicit empty
`process: {}` removes process-owned entries in the new version; absence retains
the legacy grammar and canonical encoding. Publication/replay and private reads
use the existing Project input owner, including authorization, expiry and
unknown-write recovery; no criteria journal is created.

### Reviewed Project Runtime settings

`PublishFactoryRuntimeSettingsCommand` and `GetFactoryRuntimeSettingsQuery` use
existing Project administration/content authorization and the ordinary role/profile
handlers. Their operation-shaped store port has memory and PostgreSQL adapters.
REST authoring and the separate Console AI settings view are available. Publishing these
records does not change installation inventory or start execution.

Settings belong to an existing Project/Runtime alias and retain exact toolchain
pins, named structured MCP entries, existing integration selections and a finite
permission set. They do not copy a whole profile or the model-discovery cache.
Programmatic installers attach `FactoryRuntimeSettingsSupport` to the existing
choice catalog, declaring supported MCP transport families and qualified stdio
paths/executable pins. These private paths are not generic discovery metadata.
Without that declaration, new MCP transports cannot be configured. Installation
file and local-stand wiring remain separate from these application contracts.

Qualification reuses the existing permission intersection and managed integration
checks. HTTP endpoints require an explicitly permitted canonical host; embedded
URL userinfo and undeclared bearer environment mappings are rejected. Stdio
requires an installed exact path, permitted executable/argv and declared environment
names. Configuration does not resolve credential values, launch commands or contact
MCP/model/provider endpoints. The common MCP transport/pinning contract and server-name
validation are also used by the existing Codex adapter, preserving its wire format.

Publication retains immutable positive revisions and verified content digests, with
current-version replacement, scoped idempotency and shared audit/outbox evidence.
An exact retry returns its original receipt before mutable capability lookup while
still requiring current Project authorization. Historical reads retain original
transport content after replacements; no latest defaults are substituted. The
shared memory/PostgreSQL journal test contract covers these persistence semantics.

PostgreSQL migration 0104 adds one append-only `factory_runtime_settings` table,
keyed by Project, Runtime alias and revision. Publication uses the existing Project
row lock and scoped mutation transaction, committing the revision, original receipt,
audit and outbox together. Reads verify the core content digest and its row identity.
Audit/outbox payloads contain only Project/Runtime/version/digest metadata, not MCP
transport content. An interrupted transaction leaves no settings or replay reservation;
a replacement retry through a new connection returns the original historical result,
even after later settings changes.

The common capability read overlays reviewed settings before authorization filtering.
Profile discovery, details, validation and admission therefore use the same configured
MCP/integration pins and narrowed permission choices. Runtime administration reads the
independent installation ceiling, allowing a later reviewed update to restore choices
within that ceiling. Publication checks the complete derived catalog under the same
Project lock, so competing Runtime saves cannot overflow its shared choice limit.

Changed toolchain pins require a new review before that Runtime is selectable again.
Withdrawing transport support or the authority required by its reviewed settings removes
configured MCP choices from new selection; ordinary profile reads also filter current
integration access. These checks do not delete the original settings or change retained
profiles. Dedicated authorized settings reads continue to expose their historical content.

Changing an integration alias removes installed MCP choices pinned to its previous exact
binding; it never rebinds those transports implicitly. Configured replacements retain their
own reviewed pins. Shared profile qualification requires every environment name declared
by a selected configured stdio transport or HTTP bearer mapping. Unselected transports add
no environment requirements, and missing mappings are rejected before execution rather
than inherited from the host.

The native materializer and output verifier share one batched exact MCP lookup alongside installed
transports. PostgreSQL reads candidate settings once per batch, filtered by the selected
revisions and server names. The lookup checks Project, revision and complete immutable reference, including
the content digest; it never substitutes the current settings. Replacing or removing an
entry leaves prior transport content available for retained invocation recovery. Only
profile-selected servers and explicitly mapped environment names reach the plugin;
dispatch still rechecks managed integration access and independent execution grants.
Static profiles and manual Factory intake keep their existing path when no settings apply.

Runtime HTTP authoring uses the existing optional role/profile facade:

- `GET /api/v1/projects/{project_id}/factory-runtime-choices` requires Project
  Administer authority and accepts the ordinary `limit`/`after` alias pagination.
  It exposes qualified transports/executable choices, independent permission ceilings
  and environment names, never environment values or logical secret locators.
  Existing Integration Connection, resource and Project-access endpoints remain the
  integration selection catalog; Runtime configuration creates no connections or grants.
- `GET /api/v1/projects/{project_id}/factory-runtimes/{alias}` requires Project View
  and returns `{ "settings": null }` when unconfigured. The `/versions/{version}`
  read returns exact historical content, or 404 when that revision is absent.
- `POST .../factory-runtimes/{alias}/validate` requires Project Administer and accepts
  `{ "expected_version": null, "definition": { ... } }` for creation, or the displayed
  positive revision for replacement. It returns normalized candidate `settings`
  through the same installed-limit/integration qualification as save, without writing
  a revision, reserving a replay key, refreshing models or contacting an MCP service.
- `POST .../factory-runtimes/{alias}` saves that same reviewed body with
  `Idempotency-Key`. A stale body revision returns 412; different intent under an
  accepted key returns 409. Retrying the original body/key returns its original
  receipt after later updates and still requires current authorization. Final version
  and aggregate catalog-capacity checks remain atomic at publication, so review is
  not a reservation. Every successful content/setup response uses `Cache-Control: no-store`.

OpenAPI reuses the existing toolchain, Integration binding and permission schemas,
and describes bounded HTTP/stdio MCP rows. The Console Runtime API client uses generated
types from these contracts and adds no provider rules, fixed model list or implicit retry.

Console **AI settings / Настройки AI** has **AI agents** and **Runtimes** views under
an explicit selected Project. Its Project chooser supports hierarchy and pagination;
the Project name links back to its ordinary workspace. The Factory AI-agent shortcut
opens this same Role-backed catalog and profile editor. Worker Agent/Pool management
remains in the Agents section.

In Runtimes, select an installed alias and configure named HTTP/stdio MCP rows.
Stdio selects an installed executable, separate argv entries and approved environment
names; HTTP bearer authentication selects a logical secret environment name, never a
credential value. Optional tool names remain a finite explicit list. Integration
bindings select existing connection metadata and currently granted Project resource/
capability pins, with a link to existing integration access administration. Removing a
binding does not silently detach its dependent MCP: the server must qualify the edited
configuration again. Permission controls reuse the common editor, display installed
numeric maxima and prevent new selections in unenforceable backend categories; existing
unsupported selections may be removed. Unsupported resource limits explain the backend
restriction while a positive retained value remains; clearing it removes the zero-only
control. Saving cannot widen independent execution grants.

If installation pins change, explicitly adopt the current Runtime installation before
review. This updates the settings draft, without rewriting existing profiles or executions.
Review first calls the read-only validation contract, then the ordinary confirmed-command
dialog publishes that frozen request. On conflict, explicitly refresh the current version
and review again; the MCP, integration and permission draft remains in component memory.
Transport retries use the same scoped key through the common command helper. Draft contents
are not written to URLs or browser storage. Local-stand Runtime settings use the same persistent PostgreSQL journal.

In the profile editor, **Configure Runtime / Настроить Runtime** opens the Runtimes
view under the same Project. Return through **AI agents** (or browser Back) to refresh
the available capability choices. The mounted profile keeps its unsaved name, model,
instructions and selections; newly configured bindings are not automatically adopted.
An MCP dependency names the integration that must be selected separately. Checkboxes
select exact configuration/integration pins, not whichever revision now has the same
alias. Removed or changed selections remain in the draft with an explanation and an
explicit removal action; selecting an available replacement replaces only that binding.
The shared permission editor also retains removed tool/plugin/executable pins, logical
profiles, network hosts, mounts, command permissions and output kinds as checked values
marked unavailable. They can be removed individually; removed values cannot be newly
selected without becoming available again. This does not reset the model, parameters or
instructions. The ordinary profile validation/publication contract still checks current authority.
Empty MCP/integration categories and deny-all permissions show guidance rather than
empty frames or editable zero-only limits. The setup view explains installed support;
capability/authorization failures use the shared error states rather than an empty-list
message. Integration access/resource read failures do not also claim that the grant list
is empty; that guidance requires successful reads. When browser Back hides a profile
confirmation, its keyboard capture is suspended. Returning to AI agents restores the
same reviewed confirmation; it is not published or discarded by switching views. Setup
neither publishes the profile draft nor changes historical profiles.

The [packaged Runtime-to-MCP qualification](../testing/backend-contracts.md#packaged-nested-model-execution-and-restart)
uses these same REST settings and profile contracts, the ordinary compiler and a
finite MCP process in Microsandbox. Its English/Russian Console checks also cover
the setup-to-profile handoff and explicit adoption of the configured binding.

### Reproducible AI-agent execution packages

`FactoryRoleExecutionPackage` assembles an explicit core snapshot from the existing
Task Envelope, Context Manifest, exact role/profile content, ordered Project rules
and selected skill inventories. Project rules reference `policy` inputs in that
same Context Manifest and must match their exact UTF-8 digest and size. Rule,
shared-role and profile instruction layers remain separate, with Project rules
controlling; this records precedence rather than proving that a model obeys text.
All runtime/model parameters, environment/CLI, MCP/integration bindings, technical
pins and stage task/output contracts participate in the versioned package digest.

`FactoryRoleSkillBundle` pins a canonical relative-path inventory using existing
Artifact references, including root `SKILL.md` and supporting files. It reuses
Context file/byte bounds and rejects file/directory conflicts. The package requires
exactly the profile's selected bundle references, the original role and Context
pins, required Context entries and matching task toolchain. Task permissions and
budget may only narrow the selected profile. Shared instruction bounds and the
common 1 MiB document bound apply; restoration repeats validation and rejects
unknown contract versions or substituted content.

Assembly performs no catalog, filesystem, credential or provider lookup and grants
no execution authority. Skill/task file bytes remain under their existing Artifact
owner. Project skill-folder import and protected-input preparation are implemented
below; the ordinary compiler integration is described next, while profile/Run
retention remains task 3.5. Callers still qualify
current installed capabilities and authorized inputs before executable admission.

### Project skill-folder imports

`ProjectSkillImport` accepts an explicitly reviewed regular-file set and expected
SHA-256 values under Project administration authority, without Factory execution
permission. It requires root `SKILL.md`, retains every declared supporting file,
and rejects links, duplicate/unsafe paths, file/directory conflicts and changed
reviewed bytes before reserving objects. Existing Artifact/Context bounds apply:
nonempty files up to 16 MiB each, at most 256 files and 64 MiB in total, with
portable relative paths. No workstation directory or setup hook is opened.

`ProjectSkillImportStore` retains metadata and receipts in memory contracts and
PostgreSQL. Bytes use `ArtifactBytePublisher`/`ArtifactByteReader` and the configured
object backend. Reservation records the complete cleanup inventory before I/O;
only the complete verified tree becomes visible in the bounded Project catalog.
Project and accepted management security scope partition replay. The same key and
reviewed tree recover the original receipt; changed intent conflicts. Explicit
reimport with a new key creates another immutable version and preserves earlier
references. Pending retries resubmit the exact reviewed bytes.

Staging uses the shared five-minute Project input preparation deadline. Expired
imports cannot publish or renew their deadline. The existing private-input cleanup
worker claims their objects with a durable fence before deletion and retries
failed deletions. Its shared recheck interval also removes late writes from an
interrupted publisher. Published bundles are excluded from abandoned staging
cleanup; profile/Run/Build retention and holds are integrated in task 3.5.

The trusted compiler can prepare selected complete bundles through `materialize`.
It checks Project ownership, exact manifests, aggregate Context bounds and all
protected destinations before reading files, then verifies every retained byte
identity. Missing or substituted content fails without an ambient/global fallback.
The resulting unchanged `ProtectedInputManifestV3` uses the existing Artifact input
transfer and Agent materializer, with no provider URL or new file backend. Import
creates no Work, Build or executable grant. REST uses this same import owner
(see the Project skill routes below); Console offers reviewed folder import
inside the open profile draft.

### Role packages in ordinary Build compilation

The version-1 `factory_profiles_file` separates executable installations from
Project authoring choices. Within `projects`, optional `role_profiles` entries
are keyed by an existing node-capability alias and contain `ceiling`, `parameters`,
`public_environment` and `enforcement`. `ceiling` is the complete ordinary profile
definition, with exact toolchain and Build Configuration pins; the alias resolves
its installed executable. The selected Build Configuration must belong to that
Project. Parameter/environment values use the existing closed Flow schemas.
`enforcement` declares the supported local permission categories.

The trusted installation inventory includes historical aliases and exact bindings;
it is not a new configuration draft. The complete private file is bounded to
4 MiB, and native executor collections retain their independent 256-entry bounds.
Ordinary configuration input and compatibility lists keep their existing
256-entry bounds. Duplicate alias names remain invalid. Authorized discovery
removes invisible entries without reapplying the draft limit to installed history.
Applying saved Project Runtime settings uses the same inventory distinction:
historical executable aliases do not consume a new draft's choice capacity.
Settings still require installed transport/executable support and intersect the
installed permissions. Reading capabilities after an upgrade preserves both the
saved settings and exact historical pins; it does not republish or prune them.
The ordinary bounded catalog still rejects Runtime additions that exceed its
choice limit.
`role_profiles` remains optional in an installed Project catalog. Runtime
projection treats its absence as no declarations and preserves the original
references without inserting an empty field or inventing profile bindings.

An update preserves historical aliases, role-profile ceilings, exact native
compiler metadata and executor bindings. Existing Runs continue to use their
frozen pins; retaining an implementation does not make it current or eligible for
new profile selection. Do not remove historical entries to fit an authoring
limit: deleting their programs or images can prevent old Runs from recovering.

These entries constrain authoring and validation; they do not install Codex,
resolve credentials, start a worker, or grant a permission. Exact runtime/model and
Build availability are required. Unavailable optional skills, tools, MCP or
integration choices are removed from the available ceiling; selecting an unavailable
entry is rejected. External connections reuse existing Project integration access
and credential purposes. User-authored instructions never extend that ceiling.

Install each actual compiler/runtime independently and qualify its supported
settings. The current pinned Codex adapter supports its model/reasoning fields,
explicit public environment and installed logical secret mappings. Octa 0.7.0
accepts the additive flags `--ephemeral`, `--skip-git-repo-check` and
`--color=never|always|auto`. Arguments must be unique and select at most one
`--color=` value; conflicting flags are rejected during compilation, before
execution inputs or an ordinary Build are published. Installed MCP transports
live in the Codex entry's `mcp_configurations` and are selected by content-pinned
profile references. MCP aliases use 1–64 ASCII letters, digits, `_` or `-`. Each transport
allows up to 64 distinct `enabled_tools`, whose names contain 1–256 UTF-8 bytes
without surrounding whitespace or control characters. An empty tool list remains
valid. Stdio `env_vars` contains at most 64 distinct names; every name must also
be explicitly mapped by the selected profile. These list constraints are checked
when constructing or validating installed transport metadata. Compilation also
checks aliases and explicit profile environment mappings. A transport can bind
one exact existing Project integration grant; the grant and connection
administration are rechecked before dispatch, including retained-package replay.
MCP receives only environment names explicitly declared
by that profile; the implicit model credential is not inherited. A declaration
for another adapter does not install its runtime support.
Role-selected execution always supplies an explicit MCP server map, including an
empty map when none is selected. The qualified Codex adapter consequently disables
ambient client MCP configuration for that invocation. Standalone stdio programs
use the existing independently approved Agent executable inventory; see
[local installation and guest projection](local-stand.md#optional-factory-installation).
Keep the installation's exact identities and retained old bindings available for
existing Runs. Roll back by preventing new role-selected admissions and draining or
cancelling them with a compatible binary; preserve retained packages/history and
do not feed live new-format Runs to an older decoder.

An installed materializer can opt into `FactoryRoleInvocationSource` to obtain one
selected immutable package. An unselected exact installed static task bypasses the
source, so its storage availability cannot block static Builds. Selected profiles
always require their retained package, even when their runtime matches a static
installation; a missing package cannot authorize a fallback.
The source must use existing capability qualification, authorize dependencies and
read exact retained content; it cannot choose current catalog defaults. `ProjectSkillImport.prepare_invocation` composes the existing
skill reader with the common invocation contract, including every supporting file
under `/octacity/protected/skills/<alias>/`. Missing, extra or substituted file
identities are rejected. Credential mappings contain selected logical references
and installed variable names, never secret values or a new credential resolver.

Native `FactoryRuntimeResources::codex_executor` supplies
`FactoryStoredCodexRoleInvocationSource` for the first readonly observation package
and retains it through the common input journal. It reads exact historical Role,
Profile and imported-skill versions plus the explicitly selected Context. Replay
uses the retained package rather than current catalog heads. This stock source
supports readonly review and tool reasoning, and supplies no additional secret
variable mappings; unsupported authoring or secret selections fail closed.
Released-process qualification is tracked separately in task 9.1.

`factory_role_task_digest` binds the installed task policy to exact role/profile
references. Matching includes the ordinary Build configuration and full
plugin/executable/model pins, so sharing a runtime/model cannot reuse another
profile's invocation. This configuration identity avoids a digest cycle with the
immutable Flow. The separate package digest covers exact per-node rules, task,
Context and supporting content. Compilation verifies the Node Attempt, Context,
ordinary binding and the exact effective task permissions/budget before producing
an executable program. Selection must supply an intent with those effective limits.

Package construction and restoration require the complete selected Context
`Policy` inputs in the controlling rule layer, with exact text digests and sizes;
omitting one or all selected policies is rejected. Other Context kinds remain data,
and no ambient Project policy is discovered at compilation time.

The existing Codex compiler preserves ordered controlling Project rules, shared
role instructions, profile additions and installed stage instructions. It emits
native model/reasoning settings, explicit public variables and qualified secret
variable mappings and qualified additive CLI/MCP settings. Unknown model settings,
protected environment overrides and unresolved credential mappings fail before
publication. Explicit runtime settings map child `HOME` through a compiler-owned
variable to `/workspace/scratch`, so Octa's ambient `HOME` overlay cannot replace
it. Existing static task documents keep their retained representation. The qualified
Agent/Microsandbox installation must exclude ambient Codex configuration;
`--ignore-user-config` alone does not remove every configuration source.
These restrictions belong to the adapter, rather than a provider enum in core.

The canonical package is another protected input at
`/octacity/protected/role-execution-package.json`; its digest is retained in the
internal Task Envelope. Imported files keep their existing Artifact identities and
are merged into the ordinary protected-input manifest without copying their bytes.
The compiler reserves room for generated documents under the shared transfer
limit before publication. Existing fenced publication, ordinary Build assembly,
permission intersection and JobSpec v3 validation remain authoritative. Static
invocations bypass the role source and keep their previous documents and identities.

Internal Task Envelopes additionally support `observe` with `flow_v1` for ordinary
Flow observations; the immutable Flow outcome supplies the actual result schema.

For native Codex Structured Outputs, optional Flow properties are emitted as
required nullable properties, as required by the
[provider contract](https://developers.openai.com/api/docs/guides/structured-outputs#all-fields-must-be-required).
The adapter restores omitted optional values before domain validation, including
nested objects and arrays. Explicitly permitted enum nulls remain values;
required nulls and undeclared fields are still validated normally. Retained raw
records and the immutable Flow schema are unchanged.

This does not claim an independent candidate evaluation or relax existing
implementation/evaluation contracts. JobSpec v3 and Agent wire schemas are
unchanged. Stage selection and dispatch use the retained selection contracts below;
released-process qualification remains tracked separately in task 9.1.

### Stage profile selection contracts

A model-backed `reasoning` node may publish `profile_selection` instead of its
static `build` binding. The two bindings are mutually exclusive. Selection pins
one exact role version and 1–64 distinct complete profile snapshots, each with
its ordinary Build binding. Candidate names are arbitrary; there are no built-in
tiers or provider-specific fields. Profiles, execution references, policy inputs,
criteria, candidate mappings, selection allowance and failure behavior are covered
by the existing immutable Flow definition digest and retained admission closure.

Editable `FlowDefinitionTemplate` nodes accept this same `profile_selection`
contract instead of a `build_profile` alias. Clear that alias before assigning
the selection; instantiation preserves the exact candidates and delegates to the
ordinary node validator. The [versioned triage preset](../../config/factory/presets/triage/README.md)
documents independent stage selections and normal publication prerequisites.

All candidates use the node's task and outcome schemas. They must preserve the
same result output, category, outcome, verifier, evidence and capture/deliverable
contract. Their toolchain and Build configuration must match their complete
profile; required context must have unconditional explicit source selections.
Credential purpose must agree across candidates, and each profile's permissions
must fit the stage ceiling. Flow and Factory Configuration publication reuse the
installed role-profile capability validator and the common authorized Build
reference checks. Admission also checks Project ownership. Existing static Flows
require no role/profile catalog and keep their original serialized content.

The declaration supports `manual`, ordered `rules` with an optional explicit
`otherwise`, and `decision_api` with an exact policy and bounded input projection. Rules reuse
the common typed Flow predicates and their structural/parameter bounds. Failure
is either `manual_selection` or one declared `reserve_profile` candidate. For
every candidate, selection allowance plus its full execution ceiling must fit all
five stage budget dimensions, including the reserve. Candidates are alternatives,
so their execution budgets are not summed together.

Manual policy accepts an optional fixed `candidate`, for example
`{"mode":"manual","candidate":"specialized"}`. Omitting it records a pending
manual choice; an undeclared key is rejected at publication. The owner atomically
retains the prepared input and `FlowProfileSelectionRecord` in the common fenced
node journal before allocating an execution attempt. The input digest binds the
exact Run, nested Flow, cycle, node and input generation to the pinned candidate
closure. Repeated polling and owner takeover read this record and the original
Context without another preparation, execution attempt, budget charge, Build or
provider call. The original start time and bounded stage deadline are retained.

PostgreSQL migration 0102 stores these facts in `factory_flow_profile_selections`
with an exact frozen-input foreign key. The existing bounded metadata cleanup
removes selection rows before their inputs, without cascading history deletion. No separate worker, scheduler or byte store is introduced.
The same journal validates restored selections against the original policy.
Manual records omit the optional rule provenance field, preserving their existing
serialized identities.

Rules evaluate the frozen, schema-validated node payload through the common typed
Flow evaluator, with one shared 16,384-step allowance across the ordered rules
and their nested collection scans. Known false conditions advance to the next
rule; the first true condition selects its declared candidate. Only when every
condition is known false does the explicit `otherwise` candidate apply. A missing
operand, incompatible value type or exhausted allowance produces a typed
`missing_input`, `invalid_type` or `evaluation_bound_exceeded` failure. All-false
rules without `otherwise` produce `no_match`. These failures invoke the configured
stage failure policy; they never silently take a catch-all. Schema-invalid input
is rejected by the existing payload contract before selection, without coercion.
An earlier explicit `absent` rule can handle an optional missing field before a
later comparison requires it. Temporal predicates use the retained original
selection start time, including during restoration.

The optional record field `rules` distinguishes `matched` (with the zero-based
rule position), `catch_all`, `no_match`, and `failed` (with its safe typed reason). The input
digest and admitted definition bind the exact projected observations, schema,
ordered criteria and complete candidate profiles. Restoration recomputes the
same outcome from that frozen input and original time. Polling reuses the saved
choice without evaluating rules over a new input; its current capability
eligibility is checked separately against the live catalog as described below.

Automatic failures apply exactly one pinned failure policy before the initial
selection fact is committed. `manual_selection` keeps the candidate empty;
`reserve_profile` selects only the configured exact candidate if the current
Project capability catalog qualifies that complete profile. The same capability
validator is used during publication. A missing catalog, disabled Factory mode
or incompatible reserve leads directly to manual waiting, without trying another
candidate or provider. Store read failures use the ordinary error/retry path and
never authorize a reserve. The optional `recovery` field records `reserve_profile`,
`manual_selection`, or `reserve_unavailable`, alongside the original rule failure.
Recovery keeps the original input, start/deadline and admitted budgets; the
journal atomically retains the input and final disposition without execution
attempts or budget replenishment. Polling/restoration reuse that fact even if the
catalog later changes. Earlier records without `recovery` remain readable.

A retained choice is not a current capability grant. While the selected stage
waits before dispatch, the owner checks its exact Build configuration, runtime,
model, verifier, evidence dependencies, selected skills, MCP configurations, tools
and profile enforcement against the current Project catalog. Unavailable optional
entries are pruned from the installed ceiling, while the retained profile stays
unchanged; an unused option does not block a profile. Publication and current
eligibility checks use the same dependency filter as the authoring catalog.
Revocation, disabled Factory mode or missing enforcement returns
`CapabilityUnavailable`; it never relaxes permissions, selects the reserve or
changes the retained input, choice, deadline or budgets. Restoring the capability
allows the same choice to proceed. Journal restoration itself needs no live
catalog. Ordinary queued/running Builds wait for worker capacity through the
existing Build/Placement mechanism and retain their profile and operation;
an absence of idle agents is not capability incompatibility.

The common Flow/node owner accepts the existing `FactoryConfigurationStore`
catalog through `with_profile_catalog`; server assembly supplies it. Static
execution and unselected manual waits need no catalog dependency. No additional registry,
scheduler, table or provider fallback is introduced.

Fixed-choice retention, pending state, deterministic rules, their failure
recovery, current capability validation, live application selection commands and
selected Build dispatch are implemented. Decision provider consumption uses the
purpose-specific existing Signal bridge; a recorded reserve alone
is not dispatched execution or stage completion.
Manual task creation and static Build execution keep their existing mechanisms.

### Work admission profile overrides

The application Work admission intent accepts optional `profile_overrides`: a
bounded array of exact stage/profile pairs. A stage contains the immutable root
Flow reference (`root`), an ordered path of subflow-call node keys (`calls`), and
the final node key (`node`). An empty call path addresses a root stage. The profile
is a complete Project-owned ID/version/digest reference from that stage's pinned
candidate map. Two calls of the same nested definition have different addresses.
There are no wildcard targets, mutable aliases or per-setting patches.

Admission validates these references before resolving the repository and again
at the atomic store boundary. Duplicate stages, foreign or unpinned profiles,
unknown calls/nodes and static stages are rejected without partial Work.
The collection uses the existing Flow node-count, nesting and data-byte bounds.
Canonical stage ordering makes equivalent request ordering replay-identical.
Changing a choice under an accepted idempotency identity conflicts; an identical
request returns the original Work/Run before another VCS resolution.

The ordinary immutable Work snapshot retains the choices. Each prepared input
binds its applicable choice through the actual parent-call ancestry, and the
ordinary journal verifies that association. A matching override precedes manual,
rules and Decision API policies without evaluating rules or calling a provider.
It applies to each permitted occurrence of the declared stage, including retries
and later cycles; unrelated stages keep their configured policy. Selection
records retain the exact input and profile with no automatic rule/recovery result
or added budget. Current capability validation still applies before execution.
Existing Work and input bytes omit the optional fields when no override exists.

REST and Console admission accept optional exact `profile_overrides`.
Admission cannot replace an
already dispatched invocation or authorize
an otherwise forbidden restart, cycle or retry.

### Decision API profile selection

The three stage policies use the same pinned candidate map. For example, a stage
with `default` and `pro` candidates can declare:

| Mode | Explicit choice | Result before dispatch |
| --- | --- | --- |
| `manual` | `{"mode":"manual","candidate":null}` | Wait for an operator; `candidate:"default"` fixes that pinned candidate instead. |
| `rules` | `{"mode":"rules","rules":[{"when":{"operation":"compare","comparison":"equal","left":{"source":"path","path":"/complexity"},"right":{"source":"literal","value":"high"}},"candidate":"pro"}],"otherwise":"default"}` | High complexity chooses `pro`; a valid different value chooses `default`; missing required input invokes the declared failure policy. |
| `decision_api` | Choose an exact installed profile-purpose policy and its declared input mapping; explicitly bind its finite answer keys to the pinned candidates. | The qualified provider recommendation is consumed under its own rollout/thresholds; failure uses the stage's pinned reserve/manual policy. |

All modes require one explicit `failure`: `{"kind":"manual_selection"}` or,
for these candidate aliases, `{"kind":"reserve_profile","candidate":"default"}`.
Names such as `pro` carry no privilege. Admission overrides and live manual controls
may select only the already pinned eligible profiles and never replace a dispatched
Build. Reusing a routing policy or inventing answer keys does not qualify a profile
selector. The exact installed input projection and call allowance still apply.

The private deployment catalog accepts `profile_selectors` entries with
`selection_policy`, `project_id`, `plan`, `baseline`, `credential_profile`,
`project_permissions` and `local_permissions`. They resolve the exact capability and credential through
the existing Signal connector catalog; metadata cannot construct a transport.
The optional consumer is installed on the common Flow owner. Static, manual and
rules stages do not require it. Project, Flow, node and deployment permissions
must permit the selected transport and its dedicated credential.

The loader content-addresses the complete installed plan and narrowed authority
under `selection_policy`, using the same pinning approach as installed actions.
The Flow references that exact compiled identity; Rust installers use
`pin_policy` before registration. Changing rollout, questions, model, projection,
budget or authority creates another reference. Earlier Runs keep their original
policy or reach its configured unavailable recovery if that version is retired.
This installation identity is distinct from `plan.profile.policy`, the consuming
policy retained in the Signal request/receipt.

The capability and request explicitly declare `profile_selection`. The JEV
adapter can advertise this purpose after its finite-choice conformance checks;
the current OpenAI adapter rejects it. Profile keys are separate from routing
dispositions and cannot select Flow edges or complete execution gates. The
request must enumerate exactly the stage's pinned candidates and use its explicit
input projection. Role instructions, skills, transcripts and ambient context are not
added to that projection.

The installed threshold uses `qualify_profile_selection` to retain an
operator-owned qualification fingerprint over the exact provider, adapter, model,
question set, consuming policy, question/criteria content, probability semantics,
calibration and threshold/margin. A purpose label or
routing calibration alone cannot qualify profile control. This records trusted
installation metadata; it does not measure model quality or authorize automatic
promotion. Shadow and advisory modes retain the explicit baseline, including
when an external outcome is unobservable. Bounded control accepts only a declared
answer meeting the qualified probability and margin.

The existing private `factory_flow_profile_selections` journal retains prepared
requests, one dispatch reservation, receipts and recovery as fenced generations.
Request identity, projected input and deadlines survive restart. A reservation
permits observation, never another evaluation. If the original outcome cannot be
observed, the journal retains uncertainty and charges the full reserved ceiling
without fabricating a measured receipt. A required unusable signal reaches the
stage's existing reserve/manual policy once, retaining its request and original
receipt or uncertainty. A late result cannot replace an accepted manual choice;
cancellation, exhausted hard budgets and the original deadline remain controlling.

Calls must fit `selection_budget`; measured or unresolved provider resources are
charged once to the ordinary Run budget without allocating execution attempts or
agent quota. Unsettled ceilings remain reserved across all Run transitions and
cannot be spent by another intent or budget observation. Both settled usage and
unsettled ceilings also count against the budget of their owning Flow. Only the
latest selection revision for each frozen input contributes to these totals.
Build admission excludes
the already charged selection resources from the stage reservation and retains
the exact selection digest. Candidate
capability checks and ordinary Build compilation remain the shared execution path.

### Live profile choices before dispatch

`SelectFactoryProfileCommand` uses the existing authorized Run control handler.
It addresses one exact frozen `input_digest` (including nested Flow, cycle,
node and execution generation), an admitted Project/profile ID/version/digest
and the current Run version. The atomic control boundary accepts pending or
already selected occurrences before Build intent commitment, within the original
deadline and without cancellation or terminal state. Unknown/unpinned choices,
stale versions and a duplicate of the latest accepted intent conflict without
changing history. Acceptance retains the actor and request through the existing
audit, records `select-factory-profile`, advances the Run version and fences the
previous owner. It does not create an execution attempt or Build.

The next fenced owner revalidates current capability availability and consumes
only the latest accepted control for the occurrence. An operator may replace
an unconsumed intent after reviewing the new Run version; all earlier intents
remain retained. Consumption appends a selection generation linked to its exact
predecessor and control. Initial automatic choices, reserve/failure provenance,
manual choices and superseded facts remain immutable. The frozen input,
original start/deadline and measured budget are preserved. An unavailable
capability blocks consumption without silently choosing another profile.
Polling after consumption adds no rows.

The common journal validates the complete predecessor chain, unique generations
and canonical pinned candidates. Run version and worker ownership checks serialize
competing publication. A renewed worker fence cannot authorize an older control,
a stale generation or an automatic result after manual acceptance. The same
publication checks cover the existing one-shot reserve/manual recovery over a
retained raw selector failure; they do not restart the selector or renew its
limits. Earlier first-generation manual records retain their original wire
representation and content identities.

A selected ordinary `FlowBuildIntent` retains the exact selection digest and
Project/profile ID/version/digest alongside its immutable execution binding. The journal checks
that it references the current generation. Commitment and manual acceptance use
the same Run lock/version, so only one wins; a pending newer control must be
consumed before commitment. A committed intent, including an unknown dispatch
response, cannot be replaced by another choice. Current selection/control lookup
is derived from the retained journals without another mutable projection.
Memory and PostgreSQL share these checks and the existing tables and recovery
paths.

An identical idempotent request returns its original acceptance receipt even
after supersession, consumption, later progress or expiry, without another
version increment. Changing the intent under that identity conflicts. A receipt
confirms recorded intent, not execution. The Flow owner commits the selected
Node Attempt and ordinary Build intent together, using the frozen input and
original selection deadline. Execution permissions and budget narrow to the pinned
profile, including its elapsed-time watchdog; the Node Attempt keeps the enclosing
stage reservation. Configured phase pools retain their normal ready queue and
capacity admission before attempt allocation. The worker bypasses a candidate
whose PR write handoff is committed, including a handoff committed while the
queue is being read. A locked row needed for ordering, dependencies or active
capacity defers that policy to another pass. A handoff or cursor that changes
during selection also defers that policy while unrelated work proceeds.
Queue continuation tracks live entries, dependencies and the reservations
that currently consume capacity. When the original window of a selected but
undispatched profile expires, the queue releases its reservation and
reconsiders higher-ranked entries even if an unrelated operation holds the Run
lock. Expiry and Node Attempt admission claim the same reservation row. A
committed admission retains capacity until completion or a confirmed stop.
For queued work, PostgreSQL checks the admission deadline against its clock
after locking the reservation. For every profiled attempt, the current Server
checks the Attempt deadline and the owner lease after writing the journal.
PostgreSQL also checks the deadline in the new Build intent at commit, including
for older workers and steps without a phase queue. A technical retry uses its
own Attempt deadline even when it inherits the original profile. Expiry rolls
back the Attempt, budget charge and any dispatch marker in that transaction.
Migration 0173 reads retained history once to recover deadlines for eligible
undispatched selections. Migration 0174 takes its final lock on selection
receipts before building the table of current capacity holds. The backfill
collects attempt history once for each eligible Run, then matches receipts by
Run, Flow, cycle, node and frozen input digest using a temporary index. The
migration transaction drops that index and its table. The backfill retains
open attempts and pending reservations for the current cycle. A worker that
already read the receipt table can finish its write before the upgrade proceeds.
If the journal tables are busy, migration readiness retries the upgrade. The
receipt insert and the Run journal maintain the same reservation table for both
server versions. Older selectors retain the receipt index on policy and entry
ID while the new selector reads current reservations. An older worker preserves
the original profile deadline. A replacement owner can recover the reservation.
An attempt appended by an older worker holds capacity until its Run settles it.
Expiry seeks due reservations by policy. The capacity pass briefly locks the
live reservations, checks Run visibility by ID and fetches the original
receipts by entry ID. Under the same lock it checks for an expired, undispatched
reservation that the expiry sweep skipped. A busy reservation defers that
policy. A pool at its WIP limit or with its attempts or elapsed-time budget
fully reserved records an empty pass before reading candidates or their Run
journals. Every candidate requires positive attempts and elapsed time. With
free capacity, only candidates and their dependencies need those journals.
The Run and profile budget checks still apply at dispatch.
Completion, confirmed stop, cycle supersession and terminal Run transitions
release the applicable holds in the same transaction as the journal. Admission
records the exact Attempt ID for indexed completion and stop lookups. A pending
hold uses its Flow's current cycle, and an open Attempt keeps its hold across
a cycle change. The original selection and replay receipt stay available.
Retention removes any leftover reservation in a bounded page before deleting
its receipt.
Management counts and pages use the same eligibility filter as the queue.
Retention of a completed selection leaves the continuation valid.
Before publishing a choice or selected
intent, the owner rechecks its exclusive deadline with a fresh clock reading,
including after asynchronous catalog qualification.

Before selection, owner polling, live choice acceptance and phase-pool admission
share the ordinary stage reservation check against the remaining Run and Flow
budgets. A retained selection is actionable strictly before its original deadline;
polling and takeover cannot renew it or spend new attempts/tokens. Expiry or
exhausted hard budgets reject progress without introducing another Run state.
An undispatched expired selection cannot reenter the ready queue or keep a
phase-pool reservation. Once execution exists, its reservation remains until the
ordinary completion or confirmed stop receipt.

A manual profile wait consumes its enclosing Run WIP slot, but allocates no
Node Attempt, Build or execution slot. Cancellation follows the existing Run owner,
closes the Run and releases its WIP; a late profile control cannot revive it.
Reserve/manual selection-failure policies apply only before dispatch. An execution
failure retains its selected binding and measured cost in the normal stop/retry
history, without another selector call or an automatic upgrade.

Selected invocations require the complete exact role package, even if a technical
task could match an installed static profile. The existing compiler/materializer
qualifies that package and publishes it through the ordinary retained-input owner;
a missing or substituted package cannot authorize a static fallback. Installed
invocation sources supply original pins and authorized content, never current
defaults. Output verification reads the same private retained package through an
optional publication-store dependency and reconstructs the qualified ordinary Job,
including capture contracts. Static tasks do not consult that role dependency.

After intent commitment, takeover observes or replays the same ordinary Build
operation without consulting the selection catalog. A lost dispatch acknowledgement
cannot allocate another Build. Ordinary Build retries keep that operation, profile
and package while retaining the actual Attempt/Job provenance; they do not invoke
selection or its reserve policy.

An explicitly confirmed `RetryNode` after technical failure also retains the
preceding committed binding and original selection provenance. It creates the next
frozen input generation and a new ordinary operation under the existing retry
permission, budget and execution window; it never evaluates selection or recovery
again. Current capability qualification still applies, and a configured phase pool
requires a fresh capacity selection. Result provenance must match both the exact
input node and the committed intent profile in the common journal; another
compatible node or candidate cannot substitute its task/model contract.
REST and Console expose the application contracts in sections 7 and 8.

### Role package recovery and lifetime

Before writing compiler objects, the existing input publisher retains the complete
private invocation under the persisted node operation and current owner fence.
The snapshot includes canonical package content, exact skill transfer metadata and
qualified logical credential mappings. It must match the existing owned role/profile
versions and immutable task intent. An identical replay recovers the original snapshot;
a different package cannot replace it. A restarted materializer reads this snapshot
before consulting the optional source, so catalog replacement or local folder removal
cannot change the invocation. Foreign keys retain the exact definition versions.

Imported skills remain immutable Project catalog content, like retained role/profile
versions; reimport does not overwrite an earlier bundle. Their bytes keep the existing
Artifact object owner, and abandoned staging uses the existing private-input cleanup.
Published role compiler inputs follow Run retention, which is already scheduled after
the linked ordinary Build retention deadlines and respects Build Result holds.
The compiler input cleanup worker deletes their objects after the Run becomes hidden, then
bounded Run metadata cleanup releases the snapshot. A hold accepted before hiding
preserves the package; a late hold cannot revive released package bytes. Failed,
unpublished object writes still use the original node cleanup deadline. Storage
retention never extends the signed input download deadline. Generic package Debug
output is redacted, and audit records contain safe operation/content identities only.

### AI-agent execution capacity

A role-backed ordinary Build admission checks the current Project role concurrency
limit in its existing fenced acceptance transaction. PostgreSQL uses the same Project
lock as role publication. Active queued/running Build rows are the reservation across
all profiles and role versions; there is no additional counter or release worker.
Authoritative completion/cancellation releases capacity through ordinary Build state.
Lowering the current ceiling blocks new admissions without changing active Builds or
their retained packages. Definitions without a limit keep inherited capacity behavior.

An exhausted role returns the ordinary transient capacity wait, preserving the selected
package and operation. Retry does not select another profile. Accepted-operation replay
precedes current capacity checks, including after response loss or owner restart.
Management Build Retry rejects Factory-owned Builds in both memory and PostgreSQL;
Factory retries require the owning Run's RetryNode control and current node authority.
Existing Factory/Project/worker ceilings and manual CI/CD creation remain authoritative.

### Review role isolation

The common role invocation boundary qualifies the complete selected review profile,
even when its current Task Envelope is narrower. Independent readonly review uses
only the existing evaluator credential purpose, declares no tools, and permits
writes only to the ordinary output/scratch roots. A profile carrying source-write,
coding/delivery credential or additional tool authority is rejected during compilation,
before compiler inputs are published. Runtime-specific setting checks remain in
the installed adapter; role names confer no authority.

Skill references do not grant access to arbitrary Artifacts. Project skill preparation
resolves only complete imports from their existing Project publication owner; even
same-Project private test inventory/source publications from other nodes cannot be
relabelled as imported skill files. Missing Context requirements are rejected by the
common package contract, and existing candidate/protected-test readers and signed
input selections keep raw private test sources, hidden transcripts and unselected sibling
outputs outside model access. This is explicit selection/ownership enforcement,
not inspection of filenames or instruction prose. The retained prompt preserves
Project rules before profile additions, including attempted waivers; deterministic
validation gates remain responsible for observable compliance.

Agent registration must advertise the exact v3 semantic enforcement route
needed by each Factory Job. Host, Apple VF and Windows WHP preview do not gain
Factory qualification from their ordinary CI/CD support. Missing v3, a blocking
tool hook, workspace anchoring or another required capability leaves that Job
unscheduled or rejected; it must never select a weaker route. See
[JobSpec v3](../reference/protocols/signed-job-spec-v3.md).

## Admit and follow one Work item

Manual REST admission can also select `source: {"kind":"project_input_v1"}`
and omit both `repository_id` and `repository_version`. The server binds the
Project and exact admitted Artifact manifest without a VCS lookup, Repository or
revision placeholder. The response omits `base_revision` for this form. Reusing
an admission key with changed inputs conflicts; repository-backed request bytes
and replay fingerprints remain compatible. This Work identity grants no code
access: executable source modes are validated separately. Migration 0108 retains
existing history; keep readers capable of the new form while such Work exists.

1. Select the owning Project, exact enabled Factory Configuration and Repository
   version. Confirm that the immutable Flow closure, budgets, permissions,
   profiles, input retention and mandatory verification are the intended ones.
2. Prepare task and acceptance Artifacts through an ordinary Build and select
   their exact retained references. The current manual intake requires those
   inputs. Direct-text quickstart and a unified Work card are separate proposals,
   not prerequisites already supplied by this release.
3. Admit Work through [management REST](../reference/management-rest-v1.md#optional-factory-management)
   or **Admit Work** in the [Factory workbench](operator-console.md#manual-work-and-run-investigation).
   Keep the confirmed request and idempotency key for exact transport replay;
   never silently resample a branch, input or Configuration after an unknown
   response. The server returns the original Work/Run and frozen base revision.
4. Follow the Run's current Node Attempts and linked Builds. The pinned graph
   explains permitted control and Context/data routes; the execution journal
   records what happened. An absent row on a bounded page does not prove absent
   work. A model recommendation or completed implementation Build does not mean
   the candidate is accepted.
5. Answer a declared HumanGate or bound operation with its exact typed value,
   target and current Run precondition. A recorded command is intent awaiting
   owner processing, not a successful node, delivery or deployment. A stale
   response requires explicit refresh and review.
6. Inspect deterministic evidence, independent Assessments and the Decision for
   the exact candidate. Retain its ChangeSet and immutable result references.
   Delivery for review and policy-qualified promotion remain separate actions;
   no screen or model summary grants merge authority.

Every step is available headlessly. The Console has no separate lifecycle
authority, and leaving an unconfirmed form publishes no Work or configuration.

### Follow a Delivery pull request

#### Enable continuation for new Delivery Runs

1. Publish a Flow from `ticket-delivery:v14` for a repository-neutral pipeline
   or `ticket-delivery:v15` for OctaCity's declared repository checks. Publish an
   enabled Configuration selecting that exact Flow, with automatic admission in
   its launch policy and the Coder, independent Reviewer, verifier and trusted
   publisher approved for the repository. The Flow must keep its released
   `delivery-pr-rework:v2` input. The publisher must support ordinary PR
   publication and conditional updates to the original branch. Use a publisher
   with Delivery protocol v3 to recover a pending verification comment after
   the PR head advances or the PR closes.
   [Pipeline authoring](factory-pipeline-authoring.md)
2. In the Server's private `integration_management.catalog_file`, configure
   `review_polling` and add `continuation` to the installed GitHub
   `review_readers` entry for this Project. Match the exact published
   Configuration and root Flow references, local Repository UUID and immutable
   publication target from the original Delivery admission. The read-only
   adapter must support review protocol v2 with `workflow_checks = true`. Keep
   the Project's `repository_read` grant and the publisher's scoped write grant
   active. Install the catalog through the Server's normal deployment.
   [Reader setup](../reference/issues.md#review-attachment-and-retained-http-observations) ·
   [Catalog fields](../reference/protocols/work-source-reporter-v1.md#polling-a-confirmed-delivery-publication)
3. Use `continuation.required_checks` to select the CI jobs and declare what
   their failures mean. Add `continuation.rework` with a positive `max_rounds`
   and the authorized `reviewer_ids` to allow follow-up Runs. A policy without
   `rework` only observes the PR. The Server enrolls a matching confirmed
   Delivery publication from its retained Issue Run. A manually attached link
   remains available for inspection and carries no automatic admission
   authority on its own. If Delivery created a draft, mark it **Ready for
   review** in GitHub before expecting a follow-up Run.
   [Admission contract](../reference/protocols/work-source-reporter-v1.md#durable-admission-of-a-delivery-rework-intent)

#### Feedback and limits

- **Human review.** Submit **Request changes** on the current PR head from a
  human account whose numeric GitHub user ID appears in `reviewer_ids` and
  still has `write` or `admin` access. The latest unambiguous submitted decision
  from that reviewer on the head controls eligibility. Coder can receive bounded
  notes from that review and its inline findings. Approval keeps an open PR
  under observation for checks and manual merge.
- **Required check.** Configure the exact job name, producer ID, workflow ID
  and event, such as `pull_request`. This is the continuation policy's list of
  checks. The Server verifies that the latest workflow run and the latest
  attempt of the job belong to this PR and SHA. Use `test_defect` only when the
  job reserves `failure` for test defects. Use `infrastructure` or
  `unclassified` for other failure meanings. A passing retry supersedes an
  earlier failure before admission. Missing, incomplete, cancelled, skipped,
  timed-out and infrastructure results remain visible without triggering code
  rework. [Check identity and retry rules](../reference/protocols/work-source-reporter-v1.md#server-reconciliation-of-required-checks)

  On OctaCity, keep **Delivery tests** configured as `test_defect` for the
  `pull_request` event from the verified `ci` workflow and GitHub Actions
  producer. It consumes portable Factory assertions and product reports from
  the existing Rust, Vitest, Playwright, PostgreSQL and MinIO jobs. The product
  report must contain a completed assertion failure from the PR head's tree.
  The most recent attempt of the matching `ci` push on the exact base SHA
  must have passed the corresponding job. If the merge tree differs from the
  PR head, CI still tests the merge tree and withholds its product rework
  verdict. Missing reports, interrupted runs and setup failures supply no
  product regression signal. The check identity stays the same for existing
  monitors. It admits rework at the current PR head through the existing
  Flow and branch update, including independent review and protected checks.

  To exercise the check without a review account, publish the workflow before
  starting a fresh Delivery Run. Mark its draft PR **Ready for review**. On a
  disposable PR branch, a change to the tested code that breaks an existing
  assertion should fail **Delivery tests**. Inspect the Issue's continuation
  for the check failure and the follow-up Run at that exact head. Confirm that
  the rework appends its verified commit to the same PR.
- **Capacity.** The original Run finishes when it publishes. Waiting for
  feedback, CI, an available slot or a merge uses only Server polling. At most
  one rework Run is active per PR. A qualifying review and check failure can
  enter the same Run. The per-PR allowance counts accepted rounds, including
  cancelled Runs, across all heads. When exhausted, the reason stays visible
  and polling continues for closure or merge. Each v2 Run carries at most 12
  bounded findings. [Polling and input bounds](../reference/protocols/work-source-reporter-v1.md#polling-a-confirmed-delivery-publication)

#### Require product CI for merging into main

Install the [OctaCity ruleset](../../config/github/product-merge-ruleset.json)
with a GitHub credential that has repository **Administration: write**.
The rule requires the existing GitHub Actions checks against current
`main`: all three **quality** jobs for Rust tests and repository contracts on
Linux, macOS and Windows,
**operator console** for UI tests and the released browser slice, and
**coverage** for workspace coverage and the PostgreSQL and MinIO contracts.
Choose these checks from GitHub Actions and leave the ruleset active without
bypass actors. A failing, cancelled or missing required job keeps the merge
blocked even if the rework signal is skipped.

Use the following commands when this repository ruleset does not yet exist.
For an existing ruleset, update its matching ID and retain other rules.

```sh
gh api --method POST repos/OctaHive/OctaCity/rulesets \
  --input config/github/product-merge-ruleset.json
gh api repos/OctaHive/OctaCity/rules/branches/main
```

In the effective rule, verify the five check names, the GitHub Actions
integration ID and the requirement to test against current `main`. On an
open PR, use GitHub's Checks view to verify the reported SHA and the required
checks. Inspect the failed job for runner, checkout, compilation and
service startup failures. `Delivery tests` is the signal for Factory rework.
Branch protection uses the original product jobs, since GitHub can accept a
skipped check for merging. Existing PRs gain the expanded rework signal when
their PR CI executes the updated workflow.

#### Inspect and recover a continuation

Open the Issue's **Results → Pull and merge requests** and select its PR. The
**Delivery continuation** panel shows the head and time of the last accepted
monitor observation, the human review state and required external checks for
that head. It distinguishes waiting for checks, human review or manual merge,
queued or running rework, blocked rework, and a closed or merged PR. Waiting on
the PR uses Server polling without reserving execution resources.
Registration follows publication in a separate worker. The original Run and
the first Results page make up to three local discovery retries at 15-second
intervals. The Results page checks each PR for a monitor and shares that limit
across the page. Only discovery timer requests spend the Results allowance.
Returning to the tab, opening Checks, reading the Issue summary and polling for
existing monitor or Run progress leave it available. A newly attached PR
without a monitor starts another series when a separate read finds it after
the previous series ends. PRs first seen in discovery responses share that
series, including PRs first seen in its third response. Moving between pages
in the same Results view preserves the remaining allowance. If Checks keeps an
in-flight discovery request alive after leaving the first page, its response
still belongs to the original series. Discovery stops early once all listed
PRs have monitors.
An original Run with a receipt makes one additional retry a minute
later, then checks again when the tab regains focus. A receipt can exist on
a Flow with no monitoring policy. An admitted PR rework Run checks once a
minute while its local projection is missing and the tab is visible. When a
PR closes or merges during a rework Run, the card keeps reading local results
until it has a completed or cancelled Run with settled results. A stopped Run
stays in that refresh cycle so the card can show a later retry or cancellation.
The Server's provider polling ends independently.

The card links to the original Delivery Run and up to three recent follow-up
Runs visible to the caller, with active work first. Each follow-up shows the
head it started from. The most recent visible verified publication has its own
commit, public verification and PR summary status, even after its Run leaves
the recent list. For older receipts the card reads the exact Run for its
verifier proof. The first successful empty response starts a series of up to
three discovery retries at 15-second intervals. A response containing the Run
resets the discovery budget. The Issue card and the Run page share a separate
policy for HTTP 503. During an outage, they make three
retries at 15-second intervals, then retry once a minute. They keep the
verified commit visible while cached and reset the error count after a
successful response, including one that marks the proof as pending. The
branch update and summary can settle at different
times. A stopped Run shows the saved cause from its current lifecycle checkpoint
or unresolved step. This includes unavailable inputs during preparation before
an attempt exists, credential access, environment preparation, execution
timeouts, an expired profile-selection window and a rejected execution trace.
Older Runs without a specific saved cause show the general stopped state.
Open the Run for the full retained diagnostics.

Opening an older Run directly keeps its verification tied to its published
commit as the PR advances. To see the individual external checks for an older
head, open the Issue's **Results → Checks** and select the PR.
**Observation history** shows the PR metadata and aggregate check status.
Manual refresh updates PR metadata and preserves the monitor's latest accepted
observation. If a poll fails, its reason and the time of the retained
observation remain visible.

| State | Recovery |
| --- | --- |
| Provider unavailable, timed out or rate limited | Keep the retained observation and inspect its timestamp. Polling retries with backoff and honors a longer validated `Retry-After`. A Server restart resumes retained due work. |
| Monitoring or admission blocked | Match the card's reason to the catalog policy, read grant, automatic launch policy or Coder checkout. Restore the matching configuration and grant to resume. Changing the check list or round allowance changes the policy identity and leaves the existing monitor pinned to its original policy. |
| Rework could have been admitted before a restart | Check the linked Run on the Issue. Repeating the original accepted intent recovers that Work and Run. Later feedback is re-evaluated against the then-current head. |
| Independent review, required checks or retained verification inputs failed | Open the stopped Run for the specific reason. Each round uses the original Issue requirements and protected inputs, then independently reviews and verifies the new candidate. An unavailable or incompatible retained input blocks publication. |
| PR head or target changed during rework | Inspect the conflict and retained candidate on the linked Run. A conditional update appends one verified commit whose sole parent is the expected head. It requires the original open PR, its pinned target and a current write grant. An open PR's newer head is evaluated on a later poll. |
| Push response lost or verification comment pending | Recovery first looks for the exact verified commit on the existing PR. If the branch update is confirmed, the Run retains the receipt while comment recovery proceeds separately. The managed comment preserves the PR description and other comments. After a reserved comment write, recovery only looks for its marker within the retry window. An unconfirmed comment can expire with the verified branch receipt intact. |
| PR closed or merged | The monitor records the result and retires. Merge remains a human action in GitHub. |

#### Previously published Flows and Runs

Existing Runs keep their pinned Flow, Configuration, results and PR history.
Publishing or selecting a newer preset applies to new Work. It does not
retrofit a rework entry into a PR produced by an older Flow. Preset v11 stops
at `pr_rework_pending_execution`. Presets v12 and v13 can verify a rework
candidate and stop at `pr_rework_verified`. Presets v14 and v15 can append the
verified commit when their matching continuation is enabled. Earlier ordinary
Delivery keeps its original publication behavior and ordinary Issue inspection
continues to use the v1 reader. The default local stand installer still uses
its existing presets. To suspend a configured continuation, remove its policy
from the deployed catalog. Retained observations, Run history and confirmed
receipts stay readable under their existing access rules.

A customized rework Flow must identify a single root Coder reasoning step
whose input has the `factory.base.implementation_input` schema identity and
declares `pr_remediation` as an array of text. A compatible new schema version
keeps that field and the same schema identity. New rework freezes the exact
PR head for that step, including when it restores a previous candidate tree.

### Agent activity in a Run

Open the Run and use **Agent activity** above its execution journal. Each linked
Build/Job has its own ordered history and **Latest agent message**, including the
last nonempty line, the original event timestamp and the Job lifecycle state.
The active Run state and its journal refresh automatically until termination.
Newly dispatched Builds are discovered while the Run is active; Job messages use
the existing cancellable long-poll reader. Refreshing the page replays retained
server events rather than relying on browser storage.

Actual model-message chunks have a runner-owned `message_id`; command stdout,
raw invocation data and resource heartbeats are not relabeled as model messages.
Observed command boundaries and file operations can appear in the same history.
The timestamp belongs to the last meaningful event and is not advanced by a
heartbeat. A live Agent or a zero accounted Factory budget does not establish
that a model/tool call is making progress.

The latest row remains the last meaningful history event after Job termination:
freezing, publishing, cleanup and recording the result can follow the model's
final reply. A startup refusal remains visible separately so that a later cleanup
event cannot hide its cause. A successful Job does not by itself establish a
successful Run; inspect the Run outcome and the following step.

The live window retains up to 512 meaningful rows. **History from beginning** and
**Next history page** read older server pages while the latest status keeps
following the live stream. **Open execution details** selects the exact Job in
its Build. Gaps or expired terminal events produce an unavailable-history notice,
not an endless reader or reconstructed messages. Historic runtimes can supply
operation observations without separate model-message chunks.

This is the history actually reported by the executor, not a claim of complete
per-inference ATIF capture. Effective model context, private reasoning, original
tool arguments/results and historical patches are not synthesized from progress
text. The separate Octa full-trajectory capability remains subject to its runtime
capture prerequisites. Detailed logs/artifacts retain their own read rights.
Message bodies use the ordinary independently authorized Job-event reader; they
are not projected into public Issue facts or added to Coder execution inputs.
The existing secret redaction and stdout-silence policy apply to model text.

The full native journal is governed by the frozen aggregate result-byte budget,
not the 64 KiB presentation bound on a single Agent activity message. A command
or MCP result larger than 64 KiB is not rejected merely for its string length,
without truncating or rewriting the retained trace. Declared tool-response and
semantic-result limits remain independent. Artifact sizes/digests, framing, event ordering,
structure and sensitive-material checks still apply. A rejected execution journal
retains the closed `execution_trace_invalid` reason through the Flow checkpoint,
Run details and Console. The notice identifies the journal verification failure
and directs the operator to `codex-run-trace` and `codex-run-provenance`; no command
output or protected test source is copied into public diagnostics or Coder input.
Older phase-only failures keep their historical diagnostics; a server update does
not fabricate a detailed reason for them or restart their Run.

### Diagnostic archives and the full-trajectory boundary

**Execution archives and artifacts** in each Job history opens that Build's
published outputs, with the exact Job selected and keyboard focus on the output
panel. Download `codex-run-trace` with its `codex-run-provenance` when present.
The provenance describes capture coverage/status and the trace identity. A hard
runner termination can prevent these guest-produced artifacts from being
published; their absence is not evidence that no work happened.

Independently, each updated Agent keeps a private host-side JSONL copy of the
already-redacted events it actually received. See [Agent diagnostic archives](agent.md#diagnostic-archives).
That local copy survives delivery acknowledgement, timeout, lease loss and
workspace/recovery cleanup. It is not uploaded as a workload output or silently
made available to another step. The UI continues to read its independently
authorized server event history; the host copy remains an operator recovery file.
If Codex exits before emitting a terminal event, updated Octa includes the
known process exit status in the diagnostic event. For startup messages, find
the `codex_stderr` row in the local archive for the matching Job attempt.

The stable integration path is **Factory Run → node attempt → Build → Job →
execution events / published artifacts**. Original event schema versions,
command/task identifiers and ordering remain intact. No Codex-specific transcript
is reconstructed in Factory. When Octa qualifies full ATIF capture, its
`codex-run-trajectory` artifact can use this same output catalog, integrity
identity, retention and fresh download authorization. The output must first be
declared by its execution contract and allowed by the signed output policy;
this work does not pre-grant an undeclared artifact or treat JSONL as full ATIF.
A future ATIF viewer can be added alongside the existing history without
migrating it or changing Run identities.

### Environment preparation diagnostics

When the Agent positively confirms that the task was not started, Run details
show its retained environment cause: a missing/incomplete local image, registry
failure, integrity rejection, cache/storage failure, image preparation failure,
or startup timeout. The same safe cause appears in the Agent activity history.
The failed step and ordinary Build links keep their original execution identity.
Reloading the page reads the persisted diagnosis; it does not infer a cause from
missing model artifacts or translate arbitrary backend text.

For Factory-stand `image_not_cached`, restore the archive and receipt for the
exact pinned image if the Agent has no verified cache entry. Resume or retry
the original Run when supported. The Agent restores the image when the Job
needs it. An old Run that retained only a generic cause keeps that diagnosis.
Inspect the private Agent logs for additional detail. See
[recovery after a worker cache reset](local-stand.md#a-saved-run-cannot-find-its-guest-after-a-worker-cache-reset)
and [Agent environment preparation refusals](agent.md#environment-preparation-refusals).

## Provider failure, cancellation and recovery

In bounded control, treat timeout, invalid result, unsupported capability, low
confidence and unknown provider outcome as classified failures under the frozen
fail-closed fallback. Shadow/advisory retain the deterministic baseline and
record the unusable observation without granting the signal authority. Keep exact
provider/model/policy and logical request identities. Observe or replay the
original operation; do not substitute a model or dispatch the same logical
decision again merely because its response was lost. Server-side JEV credentials
remain outside Agent workloads and protected tool operations stay blocked until
their broker returns a valid recorded disposition.

Disabling a Configuration prevents fresh admission; already admitted Runs retain
their pinned versions. To stop existing Work, use the exact Run cancellation
command. Draining capacity stops new leases and is not a replacement for cancelling
an active Run. Confirm terminal stop and retained measured usage through the
journal before treating effects as stopped. Never fabricate a completion from a
killed process or delete claim rows manually.

Verified consumption from a stopped operation is retained even when tokens,
time or measured cost exceed its reservation. Such an overrun stops the node
without accepting its semantic result; it does not replenish or raise any
limit. Recovery charges the original receipt once. Subsequent dispatches and
explicit retries still reserve against the full measured usage, including the
overrun. Output verification keeps its original byte bounds. An operation with
unverifiable usage keeps its reservation while execution remains active. An
explicitly cancelled Run is different: once the ordinary Build owner confirms
that every owned Job has stopped, cancellation can settle without aggregate
usage. Its immutable stop receipt records `usage_incomplete`, unknown cost and
the original execution link; numeric counters are known subtotals, not a claim
of zero consumption. The Run becomes `cancelled` and releases active Run/node
capacity without accepting a result or dispatching a successor. The Console
shows unavailable accounting explicitly. Missing reports alone never prove that
Jobs stopped, and ordinary completion still requires its original accounting.

An Issue launch refused by the Configuration's active Run limit remains a
pending reviewed request, with no admitted Work or Run. Its persisted
`preparation_blocker` contains an allowlisted reason and observation time.
`run_limit` also records observed active/maximum counts. `failed` records a closed
failure code: invalid request, missing resource, conflict, forbidden access,
unavailable capability/dependency, internal failure or elapsed publication deadline.
No provider message, credential, document body or private path is copied into it. Confirmation and Issue history show
that reason rather than claiming preparation is running. The bounded HTTP wait
only limits acknowledgement: an owned publication continues within the existing
Project input preparation deadline after a pending response. Refreshing the
request reads its durable outcome without starting another publication. A server
restart can interrupt preparation; explicit replay uses the same frozen intent
and owner lease rather than creating a second Work. The blocker is an observation,
not a live queue position or automatic admission: stop or finish an active Run
and explicitly resume the original request while its preparation is valid, or
review a fresh launch after expiry. Reads never resume publication. A successful
association clears the blocker; late or older observations cannot overwrite
admission or newer diagnostics. Frozen inputs and security scope remain intact.

The detached publication task retains late failures and its overall timeout before
exiting, including failures after the HTTP acknowledgement. The Console shows the
safe cause in both the request detail and history list after refresh. `pending`
means that no association is retained yet; a `failed` observation means that the
preparation task stopped, not that an unknown admission commit is proven absent.
After a timeout, refresh or replay the same request to recover its original Work
and Run before considering a fresh launch. Association wins a late failure and
clears previous diagnostics. A failure to persist diagnostics emits only a safe
failure class and request correlation in the server log; database unavailability
cannot guarantee a durable diagnostic. Server/process loss still uses ordinary
leased replay; the Console does not create a new launch automatically.

Concurrent identical replay under a live Project text preparation lease is not a
failed preparation. The shared journal distinguishes an active owner from an
input conflict, and Issue publication returns the current scoped request without
recording a failure or attempting another admission. Changed inputs still fail;
lease expiry retains the existing fenced reclaim rules.

Completion diagnostics distinguish an unread journal (`Unknown`), a completed
read with no preparation (`Absent`), an observed generation and a generation
actually claimed by this invocation. Before detaching publication, the HTTP
adapter completes a scoped journal read and binds that observation. A failed read
returns an error before a pending acknowledgement; `Unknown` cannot authorize a
diagnostic write and is never silently interpreted as an obsolete generation.

The initial observation stays fixed through preflight validation. Only successful
reservation promotes it to ownership. A preflight failure can update the same
observed generation only when no live owner remains; it cannot fail a healthy
concurrent owner. The owning task can record its error or timeout even after its
lease expires, provided no successor has claimed a newer generation. Thus a
resumed early failure replaces the previous stopped attempt's reason, while stale
owners and stale observations leave the current receipt intact. Association wins
all diagnostic writes.

The store applies this policy and the update in one transaction. PostgreSQL
reuses the reservation advisory lock and row lock, including the first-reservation
boundary; the memory adapters share the journal lock and the same pure policy.
These fences are server-only and add no public Issue response field or database
migration. Internal callers create a fresh `PublishIssueExecutionCommand::new` per
invocation; clones share only that invocation's observation and ownership. A
caller running a separate completion observer binds its completed journal read
with `with_preparation_observation` before starting background authorization.

The Console can resume only from the original mounted confirmation, which retains
the confirmed inputs and idempotency key in memory. Leaving or reloading the Issue
card loses that local continuation; history refresh only reads the server request.
If a submitted launch returns while navigation is committing, its result must
not select an execution on the destination page. The Console checks the router's
current Project/Issue match before updating the URL, independently of deferred
rendering and effect cleanup. While the same card is open, selection preserves
its current section and requirements revision, and clears result selection tied
to another execution. A trailing slash does not change the Issue identity. The
already submitted server command and its idempotency identity remain intact when
the operator leaves.
Keep the confirmation open and inspect another Run in a separate tab. If local
continuation is lost, check history for the original association first. API replay
requires the original body, `If-Match` and `Idempotency-Key`; a request ID from
history is not a replacement key. Do not create another launch while admission of
the original is unresolved.

On restart, restore the same immutable profile/connector identities and let fenced
recovery use durable inputs, receipts, original deadlines and budgets. A missing
provider session is not missing authoritative state. Reporter retry/failure affects
only its independent outbox, not an accepted Flow result. For disaster recovery,
use the complete [backup/restore procedure](backup-restore.md); preserve all
Factory metadata, compiler-input objects, private configuration references and
retained candidate/evidence objects in the same consistency unit.

## Signal rollout and release qualification

The [calibration seed and comparison guide](../../tools/fixtures/factory-signal-calibration/README.md)
documents the offline routing/tool-risk corpus and comparison command. Use it
to prepare and inspect measurements; its reports cannot authorize promotion.

Routing and tool risk have independent `shadow`, `advisory` and `bounded_control`
policies. Shadow records comparison only; advisory exposes a recommendation while
the deterministic baseline acts. Do not treat either as permission to enable
bounded control. Require labeled purpose-specific corpora, exact provider/model
and probability semantics, comparison and drift/failure/latency limits, an audited
promotion, and demonstrated immediate demotion/fallback. A fixture endpoint tests
the adapter; it cannot calibrate or approve a real model. If any of those gates is
unqualified, retain shadow/advisory and the existing deterministic policy.

Retain release evidence for two independent modes:

- Ordinary CI/CD: Linux/macOS/Windows portable checks, old v1/v2 canonical wire
  contracts, packaged Host and qualified ordinary backends, headless REST,
  non-Factory Console activities, migrations, retention and local-stand lifecycle.
- Opt-in Factory: signed v3 positives/negatives on qualified real backends,
  protected input/tool boundaries, exact nested Flow/candidate/evidence lineage,
  independent agents, server/Agent restart, unknown responses, cancellation,
  audit/retention and required delivery/promotion qualification.

Use the pinned release tools and locked dependencies. Run formatting, architecture,
strict Clippy/rustdoc, tests/coverage, security scans/fuzzing, locked Console quality
checks and package verification. Record the source revision, dependency/plugin
identities, commands, outcomes and retained artifacts. A skip is not a pass; an
old successful revision cannot attest to a later correction. See
[backend qualification](../testing/backend-contracts.md) and
[security release gates](../testing/security.md).

The backend workflow intentionally runs packaged Host contracts on push. Its full
hosted matrix runs on the nightly schedule or manual `hosted` suite; self-hosted
platform qualification needs the documented provisioned runners. Do not infer
full Linux performance or Factory qualification from the push workflow alone.

External ticket discovery/reporting and an Octa-local JEV task retain the
[separate extension boundaries](../architecture/factory-extension-boundaries.md).

### Project role/profile HTTP authoring and safe selection history

All role/template/profile and skill routes are Project-scoped under
`/api/v1/projects/{project_id}`. `factory-roles`, `factory-roles/{role_id}/profiles`,
`factory-role-templates`, `factory-profile-capabilities` and `factory-skills` are
bounded current catalogs using `limit` and opaque `after` continuation. Role and
profile details have current and `/versions/{version}` reads. Templates use
`factory-role-templates/{identity}/versions/{version}?digest=...`; their version
is a release key such as `v1`, rather than an owned numeric revision.

`POST factory-role-publications` atomically publishes an optional role and a
bounded profile batch. Every supplied item carries its own
`expected_current_version`: omit/null for creation, exact numeric head for
replacement. A stale item returns 412 and publishes nothing. The request requires
`Idempotency-Key`; identical retries return the original receipt before checking
current heads. This permits independent profile replacement without copying role
instructions. `POST factory-role-template-copies` uses the same publication owner,
with explicit role/profile identities and complete settings, pinned to an exact
release template. `POST factory-roles/validate` and
`factory-role-profiles/validate` normalize content without publishing or invoking
a provider. Profile validation also requires the exact role and installed
`capability` alias. Dedicated details, validation and publication responses use
`Cache-Control: no-store`; ordinary role/profile catalogs omit instructions and runtime values.
Flow detail, validation, publication and current-page responses also use `no-store`,
because their definitions may embed retained profile instructions.

Installed profile selectors also project safe authoring facts into the existing
Factory choice `metadata.profile_selection`: exact provider/adapter/model,
question-set/calibration/probability-semantics references, rollout, baseline, finite
answer keys and probability/margin thresholds in millionths. Native installation
derives these facts from its validated selector plan; there is no second policy
definition or provider call. Restricted choice reads omit this projection when any required
provider/adapter/model/question-set identity is hidden. Instructions, question
text, credentials and provider payloads are not included. Authoring hints do not
replace publication/admission qualification.

Console explicitly maps each pinned profile to one installed answer key; profile
IDs and names are not selector answers. Flow/configuration validation checks the
complete answer domain and baseline when the exact installed policy declares them.
The runtime still checks the retained plan, input projection, call budget and
current authority before a provider call. Older catalogs without selector metadata
do not gain qualification from its absence; static/manual selection is unchanged.

`POST factory-skills` receives one logical identity and explicit regular files,
each with a relative `path`, SHA-256 and a JSON byte array. It opens no server-side
path and accepts no links or archives. The shared reviewed-tree/import owner
validates the complete tree and publishes through retained inputs/object storage.
The transport's existing 8 MiB JSON limit includes encoding overhead; common file
and aggregate byte limits still apply. Exact retries return the original bundle
reference and publication time, without object locations or file content.
The receipt's `bundle` contains `identity`, `version` and `digest`; it has the same
shape as a skill catalog item. The separate `published_at` preserves the original time.
File inventories stay in retained storage and are not included in the receipt.

Manual Work admission optionally accepts `profile_overrides` containing an exact
`stage` (`root`, ordered nested `calls`, `node`) and `profile` reference. Omitting
the array preserves the earlier request. Existing admission validates candidate
membership and immutable stage binding; no selection provider is required.

`POST /api/v1/factory-runs/{run}/profile-selections/{input_digest}` takes only
`profile`, `Idempotency-Key` and a strong numeric `If-Match`. Missing preconditions
return 428; stale versions, competing intents and post-commitment choices return
409 through the ordinary Run-control contract. A 200 receipt records accepted
intent, not execution. The fenced owner consumes that exact intent separately.
An exact replay returns the original receipt after dispatch, but current Run and
owning Project authorization are always rechecked. Execute authority is required;
this endpoint cannot replace a committed package or create a profile.

The existing paged Run diagnostic route adds `profile-selections`. It exposes
exact input/revision/predecessor/control/role/profile identities, configured mode,
rule disposition or original safe provider receipt state, original recovery and
deadline, supersession, and ordinary operation/Build links. An accepted, unconsumed `pending_control` is
reported separately from the executed choice. Retained packages are
represented only by their content digest, when published. Eligible candidate
references are computed using common current capability and control eligibility
checks; expired, cancelled, superseded and committed occurrences expose no choices.
Reads grant no reservation. These projections omit instructions, skill content,
model parameters, input facts, provider questions/results, secrets and worker
ownership. Dedicated authorized content reads remain the authoring boundary.
`thinking_level` is the display text of the selected profile's explicitly declared
`thinking_parameter`: strings remain text, numbers and booleans use their JSON
scalar spelling. It is null without the annotation. The projection uses the
retained exact profile, so catalog replacement or unavailability cannot change
historical reasoning metadata; other model parameters are never traversed.

### Shared AI-agent skills and avatar authoring

The AI-agent Role owns its uploaded raster avatar, name, description, shared
instructions and exact shared skill selections. Every profile pinned to that Role
version uses the shared skill set through the existing execution-package builder,
verified protected-input transfer and prompt renderer. New profile editors do not
copy or separately edit these selections. Retained legacy profile additions remain
readable; conflicting shared/legacy aliases are rejected. As with instructions,
changes publish a new Role version and profiles adopt it explicitly; retained Runs
keep their original content.

AI-agent deletion marks the existing role as unavailable for new use rather than
removing immutable content. Current catalogs/current-alias reads exclude the role
and its profiles; exact versions, admitted Flow pins and retained execution packages
remain readable under their existing authorization and retention rules. The common
candidate qualification rejects deleted roles for automatic/reserve selection and
new Flow publication. Live manual selection checks the role from the admitted
binding under the deletion Project fence; new automatic-selection journal appends use the
same fence. Deletion does not cancel accepted Builds
or rewrite Run history. The Console and DELETE endpoint share the ordinary reviewed,
version-fenced, audited and idempotent management mechanism.

Import a folder with root `SKILL.md`, or a collection of such folders, in the
agent editor. Each outermost skill folder is reviewed and imported separately;
its supporting subtree is retained unchanged. Console defaults identifiers to
lowercase and validates edited identifiers before import. Successful import adds
its exact version to the draft’s selected skills; saving the agent still requires
a separate reviewed publication. Use View skill to inspect retained files without
discarding the draft. Dedicated Project-authorized inventory/file reads reuse the import
record and object reader, verify file integrity, and require Artifact download
authority for content. Only bounded UTF-8 is shown inline as inert text.

The avatar is a small PNG snapshot in existing bounded Role metadata. Console
normalizes PNG/JPEG/WebP uploads; publication decodes the complete raster through
the shared safe-preview mechanism. No remote image URL, extra file store,
provider call or execution grant is introduced.

The default `tools/factory-stand` installs the actual two-stage triage pipeline,
its explicit `gpt-6.1-sol` profiles and the qualified native Codex executable.
It uses a separate private Agent-owned ChatGPT login installation and a
Project-scoped investigation MCP credential. Server retains accepted state and
results. Intake remains disabled for review; startup never creates a Run or
replays an accepted decision. Follow the [default stand procedure](local-stand.md#default-two-stage-triage)
for token-file enrollment, editable goals, readiness, activation and recovery.

Other operator-installed Runtime declarations may use plugin-owned advisory
model discovery, manual model entry and parameter choices. `default` and `pro`
remain arbitrary profile names. Transport discovery alone grants no endpoint,
credential, Project-use or execution authority. Reviewed Runtime settings and
mutation receipts belong to PostgreSQL; private executable/credential files
belong to their existing installation owners. Ordinary restart preserves both;
a confirmed destructive reset does not. An empty Runtime list indicates a
missing or unavailable installed compatibility declaration for that Project.

An installed role-profile declaration may attach `model_discovery` with an absolute
`executable`, its `executable_sha256`, and an installation-owned `environment` map.
The verified native plugin runs `--describe-models` through the existing bounded
process host. The caller supplies one JSON frame without a line terminator; the
shared host appends the single newline and closes standard input. This executable
has its own digest: a native Server discovery binary
can differ from the Linux plugin retained for Agent/Microsandbox execution. Neither
path nor environment is supplied by a Role or exposed as credential metadata.
Without this attachment, existing static capability declarations remain valid.
The [pinned Octa release](../../deployment/local-stand/inputs.json) includes the
Codex discovery timer correction: executable qualification and app-server queries
share one 10-second deadline, with runtime and stderr-drain cleanup on expiry.

Octa 0.7.1 adds the optional `model-catalog.v1` contract. Catalogs are bounded to
256 suggestions and 256 KiB; model identifiers are opaque UTF-8 up to 256 bytes.
OctaCity accepts the existing Flow scalar parameter grammar: closed object schemas
with string, integer, boolean or finite scalar enum properties. Flow bounds strings
in UTF-8 bytes: a plugin's `maxLength` becomes a conservative byte ceiling;
positive character-based `minLength` is rejected because it cannot be preserved
by the shared byte grammar. Unsupported schema constructs fail discovery
explicitly rather than weakening validation.
Runtime registration performs no model discovery. Use **Refresh models** to populate
the advisory cache; the installed model/parameter declarations remain available
before that request completes. Slow or unavailable discovery cannot consume the
Factory installation deadline or disable Flow/schema authoring. No model is
fabricated; a failed explicit refresh preserves the previous usable catalog.
Refreshes for different installed sources are
independent. An overlapping refresh for the same source fails immediately,
retaining its snapshot instead of joining an unbounded queue. Cached reads and
profile validation never discover.

Profiles retain `model_identifier` and the exact parameter values in their immutable
content and execution package. Omitted identifiers preserve legacy installed-model
behavior. The toolchain model reference still pins the installed execution/accounting
contract; the explicit identifier is passed unchanged to the runtime and checked
against observations. Exact token-rate pricing cannot be reused for a different
identifier; the installed accounting policy must support the selected model.
Refresh does not rewrite profiles, pending manual choices or retained runs.

Authenticated Agent MCP connections use a dedicated one-value private credential
profile per connection, separate from model login and server Source/Reporter
profiles. The existing installed Runtime support must approve the exact
transport, secret locator, `mcp_read` purpose and resource; saving an arbitrary
bearer variable or an allowed hostname does not grant a credential destination.
Agent private files are reread for new work, so removal or invalid rotation blocks
execution without falling back to another profile. The native plugin and actual
server/issuer must enforce the selected read/resource limits. See the
[credential qualification and dependency status](../../openspec/changes/archive/2026-10-28-enable-local-stand-runtime-mcp/mcp-execution-verification.md#task-14-independent-mcp-credentials)
for the qualified HTTP/stdio methods. The stand pins published Octa 0.11.4 with the
required native-client compatibility fixes, MCP capture, explicit execution workspace
and versioned model-message history, sanitized command history, and typed Codex
failure diagnostics. See the
[native evidence qualification](../../openspec/changes/archive/2026-10-28-enable-local-stand-runtime-mcp/mcp-evidence-verification.md)
for call/result provenance and cancellation coverage; full stand qualification
remains task 3.1.

## Common pipeline authoring

Use **Add pipeline** to construct an empty Flow graph. Saved triage definitions
use the same inspection/editing controls; the dedicated triage setup wizard is
removed. Follow the [blank-construction procedure](factory-pipeline-authoring.md)
for prerequisites, document/criteria ownership, step inputs and first admission.
See [authoring migration](../reference/factory-pipeline-authoring-migration.md)
for legacy client compatibility, exact-version preservation and the common API
contracts. New authoring requires no triage preset or previous Flow.

## Human review and unavailable review environments

HumanGate responses wait until an authorized response or Run cancellation. The
original serialized attempt execution budget remains content-bound for historical
restoration; it is not a human response timer. Existing waiting Runs can receive
responses beyond their former deadline. Execution deadlines on agents, commands,
profile selection and cancellation ownership remain unchanged. Migration 0128
invalidates only the derived action index so old timed-out rows are rebuilt;
it does not rewrite Flow versions, recorded responses or Run authority.

After the Server restarts, the worker holding the current Run lease can finish a
HumanGate from its saved operator response while the original worker's lease
would still be valid. The worker records one completion for the original attempt.

Run overview and the action queue use the same frozen action description: public
human instructions, closed standard review checks, and exact accepted source
record digests. Arbitrary findings, process output and protected input bodies do
not enter this description. Artifact preview/download independently authorize
the exact Issue/Work membership and producer. Bytes load only on explicit request,
render as inert text or validated raster, and leave memory on close/navigation.
Historical missing diffs never fall back to another Run or a newer candidate.

The Delivery preset verifies the report's candidate, input and freshness before
checking review environment availability or selecting any business route.
Unavailable public checks produce `blocked` with an environment
diagnostic; known failing public checks route to rework. Content uncertainty can
request human review with three outcomes: approve, request changes, or close.
Approval still routes through independent protected validation. Changes requested
by the operator become public remediation for the next implementation attempt;
no protected test source is added to its Context. Already admitted Flows retain
their original outcome vocabulary, including legacy abort-only escalations.

Publication consumes an exact `review_record` selected through the validation
input's accepted ancestry. Automatic approval retains the verified report's
freshness cutoff; human approval is an authorized successful HumanGate record for
the same candidate and a public-check report whose provenance is verified. A
human decision has no response expiry and does not reuse the old report's cutoff.
Independent protected validation must still be fresh before the PR is written.
Historical `review_valid_until` bindings remain supported; the two review proof
forms are mutually exclusive. Literal digests and unrelated source paths do not
qualify as review approval.

Automatic review resolves the original report and its cutoff through the declared
freshness/provenance mappings. A gate may rename or rearrange its report field
(for example, `review` to `assessment`) when its schema, mappings, predicates and
consumers are updated together. Publication imposes no additional report-field
name and does not extend the original review cutoff.

New verified Codex code-review reports stay fresh for 15 minutes from the
ordinary Job's recorded completion, capped by the earliest required Artifact
expiry. The Reviewer step still has its own execution deadline. Retained
reports keep their recorded cutoffs, including reports from older Runs.
Run overview shows the saved reason for a rejected or conflicting PR publication.
The reason is a closed code from the publication result and does not expose
the result body, protected tests or provider output.

When a verifier stops, the Run overview shows a recorded budget overrun with
its measured value and frozen limit alongside the reason its evidence is
unavailable. The Build and its available usage remain attached to the original
attempt. The summary uses the diagnostics recorded for that Run.

Conditional mappings (`IfPresent`) qualify all declared alternatives, but unused
reports contribute no publication deadline. For an automatic gate receipt, the
qualified `fresh_until` input is the frozen result of that conditional projection;
for a direct model report, its verified primary-output metadata supplies the cutoff.
Choosing an expired report still blocks publication even if another report is fresh.

The protected-test plan's `retain_until` is the original minimum storage guarantee,
not an independent deletion policy. After a long wait the reader rechecks the exact
inventory and files against actual Artifact retention and the consumer's window.
`Keep` publications remain usable without rewriting their plan, inventory, digest
or original timestamps. Actual `DeleteAfter`, expiry/deletion, unavailable bytes,
identity mismatch and model-disclosure restrictions still reject the read. Facts
and signed inputs remain bounded by actual retention and execution deadlines.

Mixed passed/failed protected checks can return to development when every failed
check carries its schema-validated, nonempty safe assertion feedback. Passing
checks need no failure diagnostics. The declarative `has_key` comparison tests an
object's field membership explicitly; unlike `exists` on a missing operand, an
absent field is a known false result. Missing observations and invalid operand
types still fail closed. Neither the gate nor remediation projects test source.

The stand's read-only Reviewer uses the installed offline UI pack in its own
scratch copy and shares `public_check_resources` with Coder and the protected-test
author (4 GiB memory, 4 GiB writable workspace, 256 processes
including threads). Its five-minute watchdog remains separate from Coder, and
`reviewer_budget.max_tokens` in `factory-delivery.json` sets its three-million-token
allowance independently of other stages. Usage sums input and output across model
calls, rather than counting only the final review. Missing dependencies or
exhausted thread resources are environment
failures, not observed application defects. Installed profiles/workers are updated
additively, preserving historical pins. Review the new compatible profiles and Flow
before publishing the Configuration; a rebuild does not rewrite a running Run.

UI preparation capacity failures retain the closed `workspace_exhausted` reason
through baseline/candidate reports, the verification gate and Run completion.
The UI distinguishes this Job disk quota from host storage and recommends
reviewing the workspace limit. Raw compiler/generator errors and protected test
source never enter the report. A confirmed terminal Job timeout separately
reaches Run failure diagnostics as `execution_timed_out`, including stops with
unknown accounting; no elapsed-time estimate or fabricated zero is required.

Protected-test preparation has its own three-million-token allowance from
`test_author_budget.max_tokens`, alongside the existing fifteen-minute watchdog.
The result analyzer retains one million tokens. Startup installs the new author
choice additively and retains previous published profiles; select that compatible
Tester profile in the dependency preview, then publish Flow and Configuration
before starting a new Run. Changing only time does not change the token budget.

Coder capture retains `change-set.patch`, bounded by `candidate_patch_max_bytes`
(4 MiB), in addition to the verified bundle/manifest. The existing capture policy
and secret-pattern checks also cover this diff. Its output grant and five-artifact
allowance are installed together; old capture bindings remain immutable. The UI
adds no runtime dependency. Bundle limits account for the shared action/material
presentation and bilingual explanations while retaining entry and asset ceilings.

Review materials select the exact candidate subject (Project, repository, base,
revision and changeset digest). Earlier candidates cannot provide its missing
diff. Artifact rows show the candidate and producing record; original Work inputs
remain available. Text/diff previews admit the capture protocol's 4 MiB ceiling,
while raster previews retain their separate 64 KiB encoded/output bound. Both are
explicit authorized reads; text remains inert UTF-8. Customized outcomes or a
different response schema use the generic human-response editor rather than
losing controls to the standard three-button presentation.
