# Build a Factory pipeline from an empty Project

For a complete Russian walkthrough of two independent pipelines, see
[Triage and Delivery through the UI](triage-and-delivery-ui.ru.md).

Open the Project's **Factory** page and choose **Add pipeline**. This opens an
empty visual step graph. No triage preset, earlier Flow, Build or demonstration
Run is required. The graph is a Flow Definition; a separate Factory Configuration
selects its exact published version and controls admission. Neither is an ordinary
CI/CD Pipeline. Definition publication and Work admission are separate commands.

For a logical execution contract, authoring, readiness, and Run admission resolve
saved bindings against the current compatible implementation. The Agent check uses
that implementation's Build, pool, and required execution capabilities. An old
physical Build reference alone does not require reselecting
the agent profile. Validation preserves the authored graph and profile settings;
the new Run retains its actual implementation pins. Missing, ambiguous or incompatible
implementations remain blockers and identify the affected node's execution contract.
This qualification also applies when the saved physical implementation remains
available: an exact match does not resolve an ambiguous logical contract.
Missing Work task Context or unsupported scoped-validation settings retain their
specific node field instead of being reported as a missing execution environment.
Cross-step scoped validation and protected-test checks use these same qualified
bindings, including the runner and inventory-producing author. They do not require
metadata for a replaced implementation. Replacing only the verifier still enforces
its current supplement policy: a verifier that does not accept additional protected
tests cannot consume an inventory produced with such tests.

When an incompatible transition requires a replacement Profile, **Update pipeline
dependencies** checks each listed exact published Profile against the selected
target on the server. Each option shows its ID, compatibility and any rejection
reason; identical names or version numbers do not imply compatibility. Pending,
incompatible and failed checks cannot be selected. A failed check offers retry
without labelling the Profile incompatible. A new target is checked separately;
late results for the previous target cannot enable an option. Selection remains
explicit, and Apply revalidates the proposal before changing the draft.

Dependency review also detects a saved Profile whose elapsed-time ceiling is
below the step's requested time, even when its installed contract is current.
The execution portion of the requested step time is the repair target: selection
overhead remains separate, and cheaper alternative Profiles keep their own time
limits. For example, a 900000 ms execution and 1000 ms selection budget need
901000 ms at the step, not a 901000 ms execution Profile. Review may reuse a
unique published Profile with exactly that execution time
and otherwise identical settings/grants (ignoring the display name and unused
Build coordinates and credential purpose for step-bound profiles; those belong
to the selected executor). This is shown in the same change
preview; no Profile is created or edited. A current-contract time-only repair
preserves the exact step, Flow execution and admission permission requests and
their manually narrowed limits. An explicitly selected longer Profile still raises
the necessary step and enclosing Flow budgets, including selection overhead;
preserving access requests does not bypass budget validation. A contract or executor change still reviews its
required permissions as an adoption. Ambiguous or otherwise different
settings require explicit selection. The completed proposal also checks profile
reference uniqueness within each step: assigning one published Profile to two
aliases blocks Apply with “Profile already used in this step.” Choose a distinct
Profile for the conflicting candidate; aliases and routing policies are retained.
Recovery uses the original captured candidate's role, result outcome and execution
time requirement. Temporarily selecting a longer duplicate cannot raise the
minimum time of a cheaper alternative. Only candidates in a selected dependency
update have replacement controls; an unaffected conflicting candidate remains
visible as read-only context. Resolve the conflict on the candidate being updated. Options show the shorter Profile's actual
limit and the step's required time, and remain disabled until both the server
contract check and the time check pass. Apply repeats qualification. No fixed
Delivery step name or fifteen-minute constant is used in this selection rule. After
publishing the Flow, explicitly publish a Configuration selecting that Flow version
before launching new Issue work; Flow publication does not move an existing
Configuration's pinned root.

Replacing a bound ordinary command keeps the step's disk and elapsed-time
requests and elapsed budget. Updating its dependency also keeps the corresponding
Flow execution and admission limits. Change those limits explicitly if the
replacement needs more resources.

Dependency adoption also follows whole-result connections: when every original
producer agreed with a consumer's saved input schema, its new schema follows the
replacement. Transparent gates and fan-out steps propagate that schema through
their copied outputs and matching terminals, including chains of such steps.
Predicates, output mappings and independently authored schemas are preserved.
Each gate outcome follows its effective mapping: an explicit outcome mapping
overrides the shared default, and fallback handling also respects the precondition
failure mapping. A complete set of outcome mappings works without `default_output`;
custom result mappings keep their independent schemas.

The same preview can repair an already-saved mismatch when the whole-result
consumer and its unanimous producers name the same schema identity and version,
but have different digests. This repair remains available when executor contracts
are already current. Inputs and copied outcomes are checked independently: an
already-updated gate input does not prevent repair of its older copied outputs
and downstream terminals. Output-only changes propagate through transparent
chains, regardless of node storage order. **Connected schema changes** lists changed node inputs,
outcomes, projections and terminals with before/after references. Cancel leaves
the draft untouched; Apply rechecks the installation and captured draft. Different
schema identities/versions, custom projections and divergent producers still need
explicit authoring; the editor does not infer a replacement from field names.
Schema-only repair preserves the exact node, Flow execution and admission access
requests, including manually narrowed draft ceilings. Existing access validation
errors remain for explicit review in the ordinary access editor. Executor
replacement continues to review and apply its required access changes separately.

If an already-admitted Run rejects selected data against its frozen input schema,
it stops before dispatching the affected step. Run details show **blocked**, the
step and a repair instruction instead of an endless running/waiting state. The
retained diagnostic includes only Flow/cycle/node coordinates and the expected
schema reference, never payloads or protected test code. It survives restart,
repeated reconciliation and accepted cancellation until cancellation is confirmed.
The initial blocker creates no synthetic attempt, Build, result or usage. If a
sibling Build was already active, cancellation keeps the input reason while
retaining its verified stop receipt and measured usage exactly once. Final
cancellation clears the current blocker only after all existing effects stop.
If the active Build's retained executor is unavailable during cancellation, the
Run overview shows both the input rejection and the unavailable execution, with
a link to that active attempt's diagnostics. Restoring the executor clears only
its wait; the input reason stays until cancellation finishes.
Cancel the blocked Run
to release its admission reservation. Publish the corrected
Flow and a Configuration selecting it, then start a new Run yourself; updating
dependencies does not rewrite an existing Run's frozen graph.

## Prepare the installation

The editor uses installed capabilities; it does not install them or copy a
workstation's credentials. An operator needs:

| Prerequisite | What to review |
| --- | --- |
| Server and storage | Factory enabled, authorized Project access, migrated PostgreSQL and retained-input/object storage. |
| Worker | An enrolled Agent/pool, ordinary Build Configuration and matching execution/result capability. Reasoning and command steps run as ordinary Builds. |
| AI execution | A compatible installed runtime/plugin/model and reusable Role/Profile with the intended instructions, skills and execution settings. |
| Isolation | A qualified backend and Agent execution contract supporting the requested source mode, mounts, paths, tools and private inputs. An unavailable mode is a blocker. |
| Credentials | Model authentication, agent MCP access and server Source/Reporter credentials installed independently, only where needed. |
| Policy | Applicable Project policy, budgets, concurrency and access ceilings; supported gate/action capabilities for the chosen graph. |

See [Factory installation and operation](factory.md) and
[backend qualification](../testing/backend-contracts.md) for installation and
enforcement. A saved profile or a readiness result is not proof of a successful
model/MCP call. Missing choices require installation/access remediation; they do
not require creating a triage pipeline first.

## Create shared documents

In Project settings, use **Project documents** to create, view or edit shared
goals, component guidance, priority meanings and other reference material.
Choose **New document** to create one, or **View** beside an existing publication
to read its formatted Markdown. **Edit document** opens the full-width editor;
switch between **Write** and **Preview**, then **Publish changes** or **Cancel**.
Publishing an edit creates a new immutable Artifact, even when its name matches
an older publication. Preview the intended publication and explicitly select it
in each recipient step. Opening, editing or publishing a document attaches
nothing and changes no existing Run.

Each step has one **Documents** list. Choose each document's role explicitly:
agent instructions retain controlling-policy semantics; reference material is
data. Neither grants permissions. An empty list is supported unless the selected
Profile explicitly needs additional Context. There are no mandatory goals/rules
slots. Follow **Input details** to reconcile a Profile's required logical input.
Project document navigation preserves the mounted pipeline draft; reloading or
leaving that editor discards unpublished changes. Private drafts are not saved
in browser storage.

## Prepare canonical Issue inputs

In Project settings, open **Issue field settings**. Administer the Project's
**Priorities**, **Components**, **Issue types** and **Sizes** independently of **Custom
Issue fields**. Initial priorities are `blocker`, `high`, `medium`, `low`; types
are `defect`, `feature_request`. Sizes initially offer `small`, `medium`, `large`.
Add, rename or retire size choices in **Sizes** and use **Up / Down** to order
them from smallest to largest. Publish the reviewed catalog before selecting
values in Issue properties or creating Delivery. Changing the catalog does not
classify an Issue or alter an already published Flow. Add the
Project's components and any ordinary text/choice/boolean/integer/date fields.
Review stable IDs, bounds and the catalog version before publishing. Rename or
retire existing choices instead of changing their identities. Project
administration and Issue editing require separate rights; publication supplies
choices without filling or changing existing Issues.

During catalog conflict reconciliation, size names and size ordering have
independent decisions, including a choice whose stable ID is `order`. An operator
may keep a local name with the current published order, or the opposite.

Create or edit an Issue with explicit requirements and acceptance, then select
its priority, component, type, size and any custom values in **Properties**.
A human can prepare it without a triage Run. Alternatively configure the
[selected-field filling](#fill-selected-issue-fields), run
triage and verify that the Issue shows applied values and their origin. An
accepted assessment card alone is not an applied classification. Resolve stale
or conflicting required fields before starting delivery.

For task-specific text, use the Issue's **Documents** view to create or publish
an immutable version. These documents remain owned by this Issue and are absent
from Project document catalogs and step document selectors. Use **Link existing
Project document** separately to choose an authorized exact shared publication;
it keeps its Project owner. In **Activity**, post or reply through the ordinary
comment form, then explicitly include the retained comment as Issue material.
Document publication and comment append neither select pipeline input nor start
execution. Review document/comment material selection separately and preserve
the exact version, owner and digest. See the
[document and comment controls](operator-console.md#issue-documents-and-exact-material-selection).

For a simple consumer, open **Issue snapshot → Configure Issue snapshot** in
the ordinary Flow editor. Select Project-backed fields with required/optional
handling. If supplementary text is needed, enable **Include explicitly selected
Issue materials**, set count/UTF-8 bounds and choose the fields/materials each
step receives under **Issue input for each step**. Confirm **Use Issue snapshot**.
This selects no producer and does not give sibling steps access to undeclared
text. The shared ceiling is 32 references / 1 MiB; narrower consumer and source
limits still apply. Publishing newer documents or comments does not replace
admitted inputs. To derive scheduling from classification, enable **Map Issue
fields to admission**. Queue weights are filled from the Project priority order
(first highest, last lowest); a unique required field whose choice IDs match platform
risk levels is selected and mapped automatically. Ambiguous risk fields require
explicit selection. Unknown risk choices start at Critical until reviewed rather
than being guessed from property names. **Advanced admission settings** exposes
manual weights and visibly labeled risk mappings. Existing reviewed settings are
never rewritten on reopen. Clearing and reselecting a priority source derives its
weights from Project order again; reselecting the unchanged source preserves
reviewed weights. Risk mappings and filters are unaffected.
**Issue filters** adds restrictions through field/value
selectors, showing only selected values; no filters means unrestricted admission.
Values within a field use OR; filters across fields use AND. Removing the last
value restores unrestricted admission for that field. Unmapped priority/risk
choices still block admission. These policies grant no launch authority or evidence.
The editor retains these settings and per-step projections when reopened or an
input alias is renamed. Under **Evidence policy**, add an alias, select the
classified input field, set required/optional and the maximum reference count,
and include that alias only in the intended step projections. If a trusted
observation is required, enter the exact environment and criterion references
(identity, version, digest) and expected finding. An ordinary field value or an
agent's reproduction claim is not trusted evidence. Reopening the form retains
these policies and projections; renaming either alias preserves their links.
Mixed bindings and exact-reference material policies remain preserved advanced
contracts.

Selecting the optional **Triage** example immediately opens the ordinary graph
editor with configured steps and routes. It has no preliminary setup form or
**Open example draft** action. Select executors on the steps and edit
**Fill Issue fields** on `classification.observed` using the same controls as any
ordinary agent. The server generates the result schema and matching save scope
from that selection. Review changed catalog definitions through
**Use current field definitions** in the result form. Opening an example never
publishes a Flow, enables intake or executes a model.

## Add and configure steps

Add reasoning steps, gates, commands or trusted actions from installed choices.
Use the graph controls or their keyboard equivalents to select, connect and
remove steps. Drawing position and step names do not determine execution order.

For each reasoning step:

1. In **Expected result**, choose **Add result** and **Save result**.
   A new result defaults to text (up to 4096 UTF-8 bytes); describe its content
   in **Step task**. Use **Result structure and limits** only when you need
   fields, alternatives or different bounds. Names/versions of the underlying
   formats are generated automatically. A unique result key is also supplied;
   edit it under technical details only when needed. Existing formats and advanced reuse
   remain available under technical details. Then choose the Role and exact
   Profile in **Executor** and explicitly use the
   profile. Compatibility and the execution binding come from Server. Inspect
   **View profile** for that selected version; browsing does not assign it.
   A fresh executor also gets a server-normalized empty data input. This is
   independent of Context: it does not copy the ticket or connect Work on your
   behalf. Existing manual input schemas and mappings are retained. Advanced
   schema and Context controls remain available for custom contracts.
   The Flow input follows the entry step while their contracts agree; an explicit
   manual divergence is preserved and must be reconciled before publication.
2. In **Step task**, write this invocation's assignment. Keep capabilities,
   reusable methods and shared skills in the agent. The same exact Profile can
   serve another step with different instructions and independent inputs.
3. Explicitly select **Task from admitted Work** for a native task-backed step.
   This connects the original task Artifact as Context. Naming a reference
   document `task` or mentioning the ticket in instructions does not connect it.
   Other Work documents/results must be connected separately.
4. Select exact **Documents** and their roles for this step. In **Tools and
   access**, inspect the selected Profile's MCP bindings and readable scopes.
   Technical references are under **Details**; secret values are not displayed.
   Every candidate Profile's declared requirements must fit the step and
   enclosing ceilings; editing task text cannot add a tool, credential or
   network destination. **Review required access** previews the resulting step,
   Flow and admission requests before **Apply to draft**. It retains existing
   requests; cancelling changes nothing. Server/agent policy still determines
   effective authority. Manual access controls remain in expandable sections.
   Overlapping mount requests that would widen a read-only parent require manual
   reconciliation; the preview does not silently broaden that parent.
5. Review **Step code**, its budget and retry settings. New steps calculate
   budgets from their candidate Profiles and selection overhead when available.
   Choose **Set manually** to override; changing Profiles or closing settings
   does not discard the override. Retry, required-branch and phase-pool controls
   remain under **Advanced step settings**. Reconcile unsupported resources
   against the selected executor's requirements.

For a command step, **Use command** copies the installed compiler's permission
request into the draft and ensures its elapsed-time and combined artifact/report
limits fit the node budget. Existing grants and larger node limits are retained.
The Delivery example applies the same budget rules during resolution. Review the
resulting Flow and admission access before publication; selecting a compiler does
not grant effective execution authority.

For example, the following assignments need no specialized agent or stage name:

| Step | Explicit assignment and selected guidance | Result contract |
| --- | --- | --- |
| Assess request | Assess fit against the selected Project goals. Search duplicates only through the configured authorized MCP tool, retain scope/coverage and distinguish missing evidence from a negative finding. Route uncertainty to review. | Bounded fit/duplicate assessments, reasons and a concise summary; verified evidence requires the configured independent provenance checks. |
| Classify request | Use the original task, accepted assessment summary and selected component/priority documents. Preserve missing or ambiguous information and recommend a route without authorizing an external write. | Bounded component/priority strings, reasons and uncertainty fields. No duplicate component/priority enum is required. |

A schema validates structure and types, not semantic compliance with prose.
Configure stronger checks or human review explicitly. Model-written claims of
verification do not establish reproduction or duplicate evidence.

In **Accepted results**, select the producing step, its result and the field
to pass. **New input** creates a bounded input format from that selected field;
you only name the input. Additional selected fields extend an object input
without copying the producer's other fields or Context. Choose an existing
compatible input field to reuse it. An occupied name cannot be overwritten.
Result edits stay in the graph draft until saved or cancelled; incomplete edits
and pending input validation block Flow publication. Publication still requires
the existing authoritative validation and confirmation.

## Connect control and accepted data separately

Set **Pipeline name** at the top of the graph editor. The name is saved with each
immutable Flow version and appears in discovery, root Flow and subflow choices.
Renaming publishes a new version; existing Runs retain their original definition.
Historical unnamed Flows display their entry step until a name is assigned.

Choose immutable versions from the **Version** dropdown. Histories larger than
100 versions expose a search by number inside the menu, keeping rendered choices
bounded while retaining access to every version. Configuration summaries separate
execution state, human-readable resource limits and intake actions; **Technical
details** retains exact policy references and original budget units.

Dependent selectors appear after their prerequisite is selected: producing step,
outcome (when needed), result field, then destination input. Each selector is
labelled. Clearing a prerequisite hides its dependent choices without removing
saved connections. The same sequence applies to executor role/profile/runtime
selection, Reporter connection/source/mapping, and automatic intake
connection/container/input mapping. Independent settings, such as the code
repository, remain available.

Format selectors display current `step.result` aliases, or the owning step's input
name. Unassigned formats retain a numbered label. **Exact format identifiers**
opens the complete identity/version/digest catalog; selecting and renaming aliases
never rewrites an immutable reference.

The **Completion result** list offers step result formats. **Technical completion
formats** retains every declared data contract for manual/custom completions;
an existing custom selection is preserved. The incoming control transition
determines the producing step; choosing a format does not create or change a route.

Connect each declared outcome to its next step or typed terminal. Gates require
an explicit predicate, result-data mapping and routes. To pass an unchanged
bounded result, enable **Choose result data** and select the root path; for a
summary, select only that field. Provide declared rejection, review or no-effect
handling for uncertainty and unmatched values.

For a downstream pipeline, open **Flow settings** and choose **Incoming pipeline
completion**. Select a published Flow completion and the successful outcomes
that can supply its input. In each consuming step, select the **Incoming** input
source and the exact format supplied by that completion. Use **Retained step
input** in advanced mappings when a downstream trusted step needs the input that
an earlier step actually reviewed. A deterministic check can mark a successful
outcome to freeze the accepted Work contract. Its advanced options control the
precondition and the data retained for specific outcomes.

A control edge makes a successor eligible; it transfers no private Context.
Configure an explicit accepted-result input/projection for the successor, with
the predecessor, outcome and selected fields. In the example, classification
receives the accepted assessment summary, not its private investigation, tools,
credentials or transcript. Even when two steps share a Role/Profile/model, their
invocations and workspaces remain separate. Server retains authoritative states,
accepted results, input identities and recovery history.

Reporter settings are separate from assessment instructions and documents. Use
an installed authorized action, explicit accepted-result conditions, target and
allowed literal effects. Label-only leaves state and unrelated labels intact;
closing requires its own authorized state change. An unmatched model value uses
the configured fallback, never an inferred label or close command. Delivery
pending/failure remains distinct from the accepted action result.

## Fill selected Issue fields

In an ordinary **AI agent** step, edit a successful **Expected result** and enable
**Fill Issue fields** (off by default). Choose core or supported custom Project
fields once. The picker shows authoritative types, choices, bounds and the pinned
catalog version. Each selected field is required by default; use **Required: …**
to make an individual field optional. Omission preserves its previous Issue value.
Save the result: the server generates its typed contract and the same guarded
write scope. No second schema, result-path mapping or manual apply step is needed.
Free-form result editing remains non-writing. **Show on Issue** is an independent
optional card; an incompatible existing card must be reviewed or turned off.

Review the existing **Required access** proposal, which requests the local writer
for the controller without adding it to the Agent Profile. Publication reviews
fields, types and requiredness under the exact step/outcome. Accepted analysis and
confirmed application are separate facts: a save can remain pending or fail with
conflict/denial without undoing the analysis. The trusted controller owns the
Issue association, invocation baseline and result provenance. It applies only the
selected accepted values; it does not enable external effects or another pipeline.

Reopening and step/outcome/display-name edits preserve field identities and the
existing generated schema. Renaming an agent result also updates downstream
**Accepted candidate from another step** bindings to that exact producer/outcome;
other producers and other outcomes retain their references. Catalog changes retain
the draft and block saving
until explicit **Use current field definitions** review. Missing fields are not
substituted: remove them explicitly before saving. Turning off filling removes
the automatic write and its unused node-local writer permission while retaining
unrelated permissions and the ordinary result.

Headless authors use the same `issue_fields` form on the existing schema query and
outcome write declaration; see [the REST field contract](../reference/issues.md#selected-issue-fields-in-factory-rest-authoring).
Project setup requires ordinary field definitions, not fixed semantic roles.
CI reports, documents, accepted-result inputs and Decision Signal routing remain
separate existing input/control settings. A reproduction choice is data, not an
independently verified observation.

## Analyze CI reports with ordinary steps

A CI-analysis pipeline uses the same primitives as any other pipeline. Select an
installed **Command** and its typed retained report. Connect only the needed
report fields through **Accepted results** to an **AI agent**. Select its primary
**Task from admitted Work**, independently of those typed report inputs. Enable **Fill Issue
fields** on its successful result and choose the Project fields to update. The
report's test verdict and successful completion of its analysis are separate facts.
A missing required report fails the producing command; it is not a passing report
and cannot supply an accepted input to the analyst.

For advisory routing, add a **Decision Signal** step, select **Decision Signal
policy**, then **Use Decision Signal policy**. This copies the installed finite
input/output contract and requests its declared access. Connect the selected input
and wire each output through ordinary routes. A published Flow is not required as
a template. Provider configuration, credentials, calibration and control mode stay
with the installation; the selector grants no additional authority. Only visible
installed adapter/policy dependencies are offered. The selector shows the exact
policy version, independently of the adapter version. A policy with multiple
retained bindings for the same Project/reference is not offered for new
selection; the installation must supply an unambiguous policy reference.
Existing admitted Runs keep their exact executors. Save or cancel an open result
form before applying a policy: the editor retains the draft and disables
**Use Decision Signal policy** until the form is resolved. Applying a policy
also waits for an in-flight **Accepted results → Use selected field**
request to finish. The editor explains the wait and then re-enables the button;
applying the policy afterwards uses its own input contract, without a late
schema-normalization response overwriting it. Reapplying an unchanged
result contract preserves its Issue card and public-result disclosure settings.
A different result contract requires fresh display/disclosure review.
A shadow policy retains its configured baseline route regardless of the
provider's advisory choice.

An independent consumer selects the saved fields in **Configure Issue snapshot**
and starts from the Issue. It retains values, catalog pins and their original
assessment provenance without selecting a producer Run. No output-to-Issue mapping,
duplicate result schema or separate apply node is authored.

For real PR publication, select an exact source revision matching the current
target-branch tip. If the branch advances, publication returns `conflict`. Start a
new execution on the new exact base and repeat the frozen candidate checks; do
not reuse old review or validation as authority for another candidate.

## Select code only where needed

Declare authorized repositories in **Available code sources**, with revision
selection, access ceiling and scope. This inventory grants no step a checkout.
In each **Step code** section select **No code** or one declared source, its
revision/candidate selection and narrowed access/scope. Unused declarations grant
no input. Disconnect referencing steps before removing a source.

Select **No code** for document/MCP-only reasoning. Its worker must support
explicit source-free ordinary execution. An empty private workspace still exists;
there is no inherited Work checkout or bootstrap repository. Gates support no-code
execution. Source-free Jobs require negotiated execution contract v4 and a
qualified Agent/backend; legacy v1–v3 consumers do not gain support implicitly.

For code-backed steps, mutable selections freeze before dependent I/O and dispatch;
retries retain those exact pins. Different steps can select repositories A and B.
An accepted candidate must match the selected repository and retained provenance.
Work's repository subject is correlation/admission data, not a mount grant.

On the qualified Microsandbox path, read-only files and inclusive line ranges are
supported. Narrow writable selections can name directories or an existing regular
file. File writes inside a read-only tree require the
[qualified guest file-mount repair](../../config/runtime/microsandbox-agentd-v1/README.md);
the parent directory and unselected siblings stay read-only. Missing runtime
qualification blocks selected-source execution. Whole-repository access also
requires its declared policy; broadening a scope is not a runtime repair.
Backend/Build/Profile compatibility remains mandatory in every mode.

For a Build that captures a ChangeSet, open **Candidate capture** on the step
and list the writable directories. The same capture settings apply to every
candidate executor of that step. If the installed compiler uses a public
deliverable policy, enable **Require deliverables**, map the accepted Work
contract from the step input, and specify permitted paths, exclusions and the
minimum files per required category. These settings narrow the installed
capability and do not grant repository access.

Under **Advanced input and Context mappings**, select the exact candidate
revision and add named **Artifact collections** from typed retained inputs.
For optional branches, set **Only when input is present** to the pointer of the
required input. Connect protected evidence only to the trusted step that needs
it. Implementation can receive a separate public summary.

## Review purpose, limits and publication

In **Pipeline purpose**, edit optional **Pipeline goals** and **Completion
criteria** and select recipient steps for each. **Save goals input** / **Save
criteria input** confirms a new immutable input and selects it in this draft;
Flow publication is separate. Abandoning the Flow does not undo an already
published input. Editing process text does not edit a shared Project document.
Project goals, step result schemas and ticket-authored implementation acceptance
retain their separate meanings.

Review the policy sections before publication:

- **Start and queue**: entry step and concurrency within one Run; Configuration
  limits separately bound active Runs and nodes across that Configuration.
- **Execution limits**: cumulative Run spending, including attempts and retries;
  step/Profile budgets narrow it. A retry does not receive a fresh Run allowance.
  New Flows calculate this budget conservatively from every declared branch,
  execution retry and bounded repeat. Admission budget initially follows it.
  Either budget can be switched independently to manual values. Graph admission
  bounds are also calculated for a new flat graph and can be set manually.
  Subflows require manual budget/bound review; incomplete calculation is not
  presented as a resolved limit. Existing published Flow edits start in manual
  mode and retain their saved values.
- **Pipeline access**: requested capability ceiling, with independently narrowed
  step access. It attaches no documents, code or credentials by itself.

In a Configuration draft, **Execution limits → Configuration run budget →
Calculation** uses the same automatic/manual control. A new Configuration starts
with its selected Flow's admission budget. Selecting another Flow in automatic
mode updates all budget dimensions in the same draft change; switching back also
recalculates them. **Set manually** keeps the entered limits across Flow changes.
On reopening, a saved ceiling different from the referenced Flow budget starts
manual; matching values start automatic. Calculation affects only the draft.
Publication freezes exact numeric limits, and server validation still rejects
an incompatible manual ceiling. Queue and access settings stay independently
configured.

Saving a changed step result updates its connected completion format when that
completion previously matched all its producers and the updated producers still
agree. Unrelated completions and deliberately different formats are retained.
An incompatible shared completion is a validation blocker: open **Flow settings →
Typed terminals → Completion result** and select the intended current result.
Console checks direct and repeat-exhaustion completion routes before the HTTP
request. The authoritative Server also returns a field diagnostic for incompatible
completion formats. Structured validation errors show the repair guidance and
request ID instead of repeating the generic `application command is invalid`.

Local validation identifies missing executor inputs, Profile access/budget/Context
requirements, unrouted outcomes and absent completions before the server request.
Budget failures identify the resource, requested value and enclosing ceiling;
technical field paths remain under Details. A server rejection belongs only to
the exact draft validated; after an edit, validate again before publication.
New Flow publications allow 1,046,528 compact JSON bytes for the resolved
closure, schema catalogue and Flow settings. This leaves 2 KiB for the mandatory
fields of a Configuration. The complete Configuration has a 1 MiB limit that
includes the selected Flow and its own settings. The server resolves retained
legacy policy references to exact Project policies before
measuring the Configuration. The editor uses the version the draft was opened
from for the strong `If-Match` on preview and replacement. If that baseline is
stale, preview returns HTTP 412 before measuring the draft size. Select
**Refresh current data**. If either publication read fails, **Retry** reloads
the comparison. Editing the draft or dismissing a rejected publication preserves
the version conflict. **Changes since the draft base** shows old values with a
minus sign and current published values with a plus sign. Bring any changes
you want to keep into your draft. Publication replaces the entire definition.
Select **Use reviewed version**, validate the draft again, then review and
confirm publication. A successful publication becomes the baseline for further
validation in an open editor. Correction links from Run details pin the
initially selected version before opening a draft. The editor remains open if
its selected identity moves outside the loaded discovery pages.
The server reads the current version from Project-scoped metadata.
Requests without the header can still preview the next visible version of an
existing identity or version 1 of a new identity.
If a document exceeds the limit, the validation panel shows the actual and
maximum byte counts for the whole document.
Historical publications remain readable by exact version.

Validate and review **Effective constraints**, their scopes and limiting sources.
Each candidate Profile has a separate access/resource ceiling, including its
Profile budget. Review these alongside the Flow/step ceiling; no candidate is
shown as selected by this preview. Exact Profile references are under **Details**.
Correct over-ceiling requests explicitly; unresolved support is not confirmed
enforcement. Validation creates no Flow, Build, Work or external effect. Confirm
the Flow publication, then create a Factory Configuration selecting that exact
published **Root Flow**. Review the **Launch policy** under **Start and queue**
and the **Access profile** under **Pipeline access**, alongside the queue and
execution limits. A new draft starts with the Project's exact defaults. Use
**View / Edit** to inspect them or select a different published version.
See [Project policy setup](factory.md#project-launch-policies-and-access-profiles)
if a default is missing or access is insufficient.

Keep the Configuration disabled until ready, then validate and publish an
enabled version. For a manual trial, use a policy that allows manual admission
and leave automatic inputs disabled. Automatic admission requires both an
enabled, authorized Source and a launch policy that allows it.

## Admit one task and inspect its result

For a manual trial, choose **Admit Work**, select the exact enabled Configuration,
and choose the Project/input subject for repository-free Work. Select **Project
documents** as the input origin and choose the exact task, completion/acceptance
and optional reference inputs; a previous Build is unnecessary. Review priority,
risk and the frozen inputs, then confirm Work admission. Use the process's own
completion input for a triage-only trial; never substitute it for missing
implementation acceptance in a later development workflow.

Optional automated input uses the separate Source editor: select the authorized
connection/container, preparation, filters and exact Configuration target;
validate, review and publish. Source preview only reads candidates. Publication
and activation are separate from manual Work admission; enable automatic intake
explicitly and inspect its saved current version. A matching preview is not an
admission receipt. Configure Reporter independently if external effects are wanted.

To start from a retained result, open the Issue and choose **Start pipeline**.
Select the downstream configuration and repository. Enable **Use a result from
an earlier run**, select the earlier Run of this Issue, then review and confirm.
Factory checks the selected Run against the published predecessor, terminal,
outcome, repository and current Issue requirements.

### Diagnose execution and resource limits

Open the Issue's **Runs**, follow the Run, and read **Run overview**. Failure
cards link to the exact producing attempt and **Open execution Build**, rather
than leaving you at a reporting gate such as `baseline_result` when a closed
execution-unavailability observation establishes that relationship. Business
rejections stay attributed to their gate. The server follows only an unambiguous chain of retained input/result digests. Missing or ambiguous
history keeps the reporting step; no current catalog lookup guesses the producer.
If the reporting gate itself exceeds its attempt deadline, the Run overview
shows that gate and its pinned time limit. This reason is persisted in Flow
diagnostics and is available without a Build for the gate. Older checkpoints
without a specific reason still display their recorded failure phase.

**Execution resource limits** compares the step request with the actual permissions
frozen in its accepted Build intent: CPU allocation, memory, disk, processes/threads,
elapsed time and descendant processes. For each narrower limit it names the
retained access Profile or selected AI Profile and its version. Equal limiting
layers are all shown. The AI Profile's effective ceiling includes its elapsed-time
budget as well as its declared resource permissions. This is allocation evidence,
not a measurement proving that a quota caused the failure. A generic
execution failure is not relabelled as a timeout or process-limit breach.

**Review configuration access profile** opens the Configuration draft at **Access
profile**. **Review step executor** opens the retained Flow version's executor
field. Review, validate and publish deliberately. Configuration corrections start from the current
publication; Flow corrections start from the recorded version. Neither modifies
an admitted Run. While a correction draft is open, creation actions are disabled;
discard it before creating another draft. Unavailable limits do not prove that
the journal was never retained: an optional history read can also fail or observe
a newer Run version. Refresh to retry reading the details.

Detail reads also recover these safe facts from old retained journals whose list
projection lacks them, after Project authorization and only for the same Run
version. These PostgreSQL reads use a consistent read-only snapshot without locking
the Run for updates. Command authorization and Issue result-version checks use
the bounded summary, without restoring diagnostic history. Lists retain their
bounded projections. No command text, model transcript,
protected test source or arbitrary output is added to this API or developer Context.

A **stopped** Run is resumable and continues occupying its admission slot even
with zero active attempts. To abandon it, choose **Request cancellation** and wait
for `cancelled` before starting another Run. Refreshing a page does not release the
slot. A queued ordinary Job is not evidence that the tests started. On the local
stand, disk pressure can pause Agent admission even while the Agent remains online;
inspect its maintenance warning and restore free space above the configured reserve.

A completed Run has finished traversing its Flow; its configured outcome may
still be `blocked`. The Run lists and overview show the exact resolved outcome,
its source step and a link to that attempt's diagnostics. A closed
`preparation_failure` explains dependency drift, API generator drift, unavailable
tools or a preparation timeout, with the corresponding recovery action.
It also distinguishes verification execution failure, execution timeout, bounded
output overflow, reported module/browser unavailability and a missing assertion
failure marker. Raw stdout/stderr, stack traces and protected test source never
become diagnostics or developer feedback. Confirmed candidate assertion failures
follow the configured classification/rework route; an implementation defect
returns the accepted candidate plus diagnostic remediation to development and
requires verification of the corrected candidate. Environment failures do not
establish implementation defects or bypass the bounded retry policy.
The updated Delivery graph also forwards `validation_feedback`: closed class
results with failed numeric observations tied to lines of the original public
acceptance document. The diagnostic agent receives that acceptance artifact;
the developer receives the same safe observations plus remediation, without
private test artifacts. Standard commands require this feedback for a conclusive
assertion failure. Command-only dependency updates do not add data mappings to a
custom existing Flow; explicitly adopt the updated graph bindings as well.
Fractional measurements must preserve the original predicate: prefer Boolean
1/0, or use the same positive scale for both operands after checking safe integer
representation and unchanged comparison truth. Independent rounding can erase
a real failure and must not be used.
Report envelope versions remain immutable: missing `report_version` preserves
historical v1 serialization and schema, while current installations select v2.
New enum values cannot silently invalidate observation of an accepted old Build.
The rework gate independently requires determinate classes, at least one failed
class and structured observations for every failed class. A diagnostic model's
`implementation_defect` recommendation alone cannot trigger blind rework; missing
feedback routes to escalation, including for a legacy imported test pack.
Candidate verification carries the same finite reason on its indeterminate class,
which the configured verification gate preserves in its typed failure result.
The summary consumes this shared class-result contract without interpreting step
names. These diagnostic facts never authorize acceptance or publication. For an installed command
observation, the overview explains `environment_unavailable` or `needs_input`
without exposing private test output. A blocked preparation does not prove that
acceptance failed and does not imply that a candidate or PR was created.
The API keeps the lifecycle state `completed` separately from
`diagnostics.completion`; outcome names and success/failure categories come from
the published Flow, not browser guesses. Downstream acceptance still requires
its explicitly selected successful terminal and outcome.

### Author ticket delivery

For UI acceptance, select the installed `…-ui-tester-assertions-…` baseline and
candidate command pair. The ordinary `…-tester-assertions-…` pair does not prepare
UI tools and remains usable for shell/backend checks in repositories without a
UI tree. This is an explicit installed command selection, independent of step
names, Issue type and pipeline purpose. Both pairs bind to the same protected
Tester inventory; select matching environments before publishing the Flow.

Prepare the [canonical Issue inputs](#prepare-canonical-issue-inputs), then
publish a consumer with an explicit Issue snapshot contract selecting its
required kind, size, component, priority and applicable evidence. It consumes
the applied Issue values, not a chosen assessment Run. Put the expected
implementation behavior in the Issue's acceptance before starting Delivery.
For each applicable case, describe the input or action and its expected result.
For a defect, include the failing scenario and a behavior that must still work,
such as an existing interface or an older saved result. For a feature, include
the success case and relevant error or boundary cases. Tester uses the accepted
criteria for that Issue to prepare its independent checks before Coder starts.
The updated stand Profiles ask Coder to separate reproduction from compatibility
checks, Tester to exercise public behavior, and Reviewer to check both coverage
and existing callers. Use **Update pipeline dependencies** to select these
Profiles for a retained Flow. Earlier Flow versions and Runs keep their bindings.
Use ordinary Flow authoring for a custom graph or open the released `v2`
example through **Start from an example** as described below. Keep **Incoming pipeline completion**
for an intentionally authored exact producer-result consumer or retained `v1`.

Build the routes in this order:

1. Route unresolved defects through the Tester reproduction step. A conclusive
   negative check ends in `cannot_reproduce`. Missing evidence or an unavailable
   environment needs its own stop or wait route.
2. Route sizes at or above the selected specification threshold through OpenSpec authoring. For smaller sizes,
   freeze the Issue's explicit acceptance criteria in the Accepted Work Contract.
   If requirements approval is needed, configure the component, size and priority
   rules and connect the exact prepared requirements to the operator gate.
3. Run protected test authoring before implementation. Give the implementer the
   accepted requirements and public test scope. Connect the captured candidate to
   an independent review and the original tests to trusted validation. Configure
   the rework limit and its exhaustion route.
   On a freshly provisioned stand, select **Tester · Delivery** for both AI steps.
   Choose **Prepare protected tests** as the author step's execution mode, and
   **Analyze CI results** for the optional analysis step. Review the required
   access for each step separately; the shared profile is a ceiling, not a grant
   of another step's tools or inputs. Connect the analysis to the mandatory
   verification Build. Factory starts that Build even if Tester makes no tool
   call; its failure cannot be replaced by an AI conclusion. Earlier published
   profiles and Flow bindings remain available for historical executions.
   After changing a mode, reconcile any incompatible permissions under **Manual
   step access**. Publication checks the selected mode's access limit; changing
   the mode does not silently remove an existing request.
4. Connect the passing review and validation of the same candidate to DevOps PR
   metadata preparation and trusted publication. Route the confirmed receipt to
   `delivered_for_review` and configure a separate blocked outcome for publication
   failures.

Publish the Flow and a Configuration pinned to that version and the reviewed
Project policies. A resolved Configuration draft starts disabled: review its
readiness and explicitly enable the manual target after validation. This does
not start a Run or enable Source intake. Qualify one Issue manually with automatic
intake and external Reporter effects disabled. Use a test publication target, then inspect the
reviewed Issue snapshot and its attribution, operator decisions, Builds and
publication receipt in the Run. Check the corresponding cards in the Issue's **Overview**. For a
reproducible test environment, see [ticket delivery qualification](../testing/manual-factory-authoring.md#ticket-delivery-qualification).

To use the optional example, choose **Add pipeline → Start from an example →
Ticket delivery · OctaCity (v9)** for the OctaCity repository. Select **Ticket delivery · v10** for other repositories. Both open the ordinary graph editor.
Both examples allow 60 seconds for deterministic gates that had a one-second
default. Set a different limit on the step before publishing if needed. Published
Flows and admitted Runs keep their original budgets.
Choose **Configure Issue snapshot** to inspect the Project definition version
and required Issue fields. Under **Snapshot admission**, map priority choices to
scheduling scores, map risk choices, and allow the supported `work_kind` values
(`defect` and/or `feature_request`). These are selections from the Project catalog;
do not maintain another set of classification enums in step outputs.

For each **Issue input field**, select the direct built-in or Project property
that supplies that template input. The current Project descriptor supplies its
type, labels and required/optional support; no semantic role binding or writer
plugin is needed to read it. A required Choice property can supply admission risk
or allowed values directly. Scheduling priority uses the required Priority input.
The existing admission mappings and per-step projections survive reopening.
Replacing an input's source clears that alias's scheduling/risk conversions and
allowed values, even if the new field uses the same choice IDs. Select the
intended conversions again; unrelated input mappings and thresholds are retained.
Changing required/optional handling alone does not replace the source.

After saving the snapshot, select the `requirements_needed` gate. Choose
**Choice field: size** and **Starting choice: size · Requirements needed**, then
**Validate and use condition**. The control uses the gate input schema's enum
order, supplied by the selected Project catalog. For example, with
`xs → s → m → l → xl`, choosing `l` routes `l` and `xl` through specification
authoring. It works for any enum input, without a Size-specific Console branch.
The released default expands against the current catalog when the draft opens;
if that choice is absent, the gate remains unconfigured until an explicit
selection. After replacing a snapshot source, review and validate the gate again.
Published gates contain concrete choice IDs: later catalog edits do not change
published routes or admitted Runs. Human requirements approval is a separate
policy; review its component/priority/size conditions as well.

Select each reasoning step's agent/Profile and installed execution mode. Use
**Tester · Delivery → Prepare protected tests** for protected test authoring.
Give that step an explicit compact test assignment within the installed test
bundle size limit. For repository-wide preservation checks, use an aggregate
checksum rather than embedding thousands of baseline file entries in the script.
Keep implementation assignments bounded as well. The native guest supplies
POSIX shell and Node; workstation tools such as Python or ripgrep are not
implicitly installed. Point the assignment at `/workspace/source`, batch small
checks, and review the Profile token budget: usage includes input tokens over
successive tool calls, including cached input, as well as output tokens.
The ordinary stand's Delivery stage allowance is configured separately in
`deployment/local-stand/factory-delivery.json` (1,000,000 tokens by default).
Triage retains its own smaller allowance. Reinstallation publishes additional
immutable Delivery bindings when the budget changes; retained Flows keep their
original pins. A Profile edited in **AI agents** may request a lower budget
within its installed capability ceiling.
Select the compatible installed baseline/candidate verification commands and the
reviewed publication target. Reproduction is optional only under the example's
explicit unresolved-defect stop route. Reproduction starts disabled in the
example draft. The preset resolver can bind the installed reproduction command
alongside the baseline command and PR update steps in Delivery v15. The Flow
catalogue supports up to 256 data contracts. Each schema object or enum still
supports up to 64 fields or choices. Configure all bindings in this editor
before normal publication. Unconfigured executor bindings and report slots
cannot be published. Choosing
an installed command connects its report contract to downstream typed consumers
and retains the configured capture policy. Examples start with no code attached. In **Available code sources**,
add the Project repository and reviewed revision, then set its access ceiling.
Use **Code scope → Selected paths** to limit the available tree to the task's
directories for individual agents. The verifier for Delivery v7 through v9 requires read-only
**Entire repository** scope on the accepted candidate. Its required Python
suites import modules from `tools/tests` and can traverse other project paths.
The verifier's source scope is independent of the Coder's writable paths.
Attach the admitted base to protected test preparation and the baseline command
with read-only access, and to implementation with read/write access within the
installed capture policy. The installed Coder instructions explain that Agent
captures source edits and generates the candidate artifacts after execution.
The isolated source may omit `.git`; the agent works on the approved files and
leaves capture artifacts and revision identity to the trusted controller.
Independent review receives a verified candidate change summary with paths,
statuses and file metadata restricted to its selected code scope. Its `complete`
flag identifies whether all captured changes are visible. Line-only selections
omit whole-file hashes and modes. The raw capture manifest and binary bundle
remain private controller inputs. Retain public regression scripts in the
candidate so review can rerun them using the installed guest tools.
For review, protected validation, failure classification
and candidate publication, select read-only **Accepted candidate from another
step → implementation → observed**. Keep deterministic gates and PR metadata
preparation without code. Review the requirements branch's source/capture scope
as well, especially when admitting large work that needs specification changes.
When opening an example in the ordinary editor, deliverable defaults use the
Project's visible installed capture scopes. Implementation and protected
validation receive the same permitted paths and one `repository_changes`
requirement: at least one added or updated file in any of those paths. A task
does not have to change documentation, tests and scripts simultaneously. Existing
forbidden paths remain in effect. These preferences grant no write access;
the selected executor's installed capture policy still bounds actual changes.
Without a qualified installed capture scope, the bundled sample remains for
explicit review. Headless qualification templates retain their stricter policy.
Under **Candidate capture → Require deliverables**, review or narrow these
defaults for the task; keep producer and validator policies identical. Already
published Flows keep their exact policies until a new version is published.
Review the requirements policy, instructions and publication settings, validate
and set the publisher's **published → Edit result → Show on Issue → Pull request**
to expose the confirmed PR in the Issue's Overview. Save the result, then validate
and publish. Create a Configuration for this
exact Flow with **Standard** launch policy and **Delivery** access profile, review
and explicitly enable it. For v7 through v9 select the OctaCity repository and the installed
candidate verifier with the v3 `factory.base.protected_validation_report`
contract. The verifier runs the manifest's required repository checks on the
accepted candidate after review. Publication requires a complete trusted report
for the same candidate and protected inventory. Version `v3`
remains available for Flows that pin a predecessor. Previously discovered
v1–v9 references still resolve their original content. The
[headless resolver contract](../../config/factory/presets/ticket-delivery/README.md#issue-snapshot-example)
remains available to API clients.

To include the verified results in every PR for this Flow, enable **Include
verified checks in the pull request** under the publisher's **Publication inputs**.
The publisher needs the validation expiry, exact review decision and PR metadata
bindings. Save and publish a new Flow version, then select it in the Delivery
Configuration. Existing Runs keep their original publication settings.
Replacing a binding path keeps the checkbox selection in the draft. Resolve
missing bindings before publishing the Flow with this option enabled.
During authoring, a publication action bound to a review proof also needs the
expiry from a qualified verifier. This applies to older targets and both
checkbox settings. Historical publication-only targets can keep their original
input contract. If a new draft supplies `review_valid_until`, that field must
come from the accepted review. The same check applies to older targets.
Authoring checks every possible proof source. At execution, the server follows
the active `IfPresent` branches in action parameters, input bindings and
retained gate results for both validation and review. This applies to
`review_record` and `review_valid_until`. An unselected review cannot block
publication or shorten its cutoff. Gate conditions use the recorded evaluation
time. The checkbox
controls whether the PR lists the Git revision, passing public modules or tests
observed by that verifier, and the overall protected-check outcome. Legacy
verifier reports without per-target results still support the protected-check
outcome. The PR contains no private test names, source or logs. The verified
section takes priority within the connector's summary limit. Long lists show
how many targets were omitted. The connector checks the assembled description
after shortening the supplied text at a UTF-8 boundary. With the checkbox off,
the supplied description must already fit the connector limit.

Once the write deadline expires, the publisher can recover a confirmed open PR
for the same operation even if the title or body differs. Recovery checks the
operation marker and revisions within the current attempt's deadline and
authority. The expired attempt cannot create a PR or update its metadata.
If the deadline expires between the first read and an update, including during
preparation of publication inputs, the action reads the same operation again
before recording an expiry rejection.

The required public plan belongs to the Flow and its installed verifier. The
protected acceptance checks apply to each Issue's behavior. Repository checks
outside the configured plan still depend on the project's CI or review policy.

Review/start the Issue against its current revision and returned snapshot
digest. The normal snapshot path asks for no earlier Run and can serve a
manually classified Issue and one prepared by a replacement triage Flow without
republishing delivery. Inspect **Runs** to compare the admitted snapshot with
current Properties; later edits do not reroute that execution. Re-review after
a conflict instead of resubmitting changed input under the old request key.
Snapshot review and detail resolve size display names from the retained catalog,
not the current Project list. A later rename preserves the original name and ID
in that snapshot; records without a retained label continue to show the safe ID.
The [headless sequence](../reference/issues.md#headless-issue-snapshot-sequence)
documents exact request/precondition handling. Enable Source intake and external
Reporter effects only through their separate reviewed configuration; completing
triage or selecting material enables neither.

An empty dependency list is valid without a dependency assessment. Nonempty
dependency claims still require applicable provenance. Admission freezes the
selected size, component, priority and reproduction decision; later Issue edits
do not change that Run's requirements branch or human-acceptance policy.
Recovery also preserves an older request's omitted empty optional dependency
list under its original snapshot digest; it does not add newly available input
to that sealed request.

For retained `v1` examples or intentionally authored producer-result consumers,
select the exact published triage completion and compatible executors, command
reports and review target. The existing **Incoming pipeline completion** controls
remain supported. **Earlier Flow version** selects an exact older publication;
it does not reinterpret it as an Issue snapshot. Upgrading uses new reviewed Flow
and Configuration versions. Connect code to the steps that need it and review
each access request before publishing.

New Flows can also select producer-result mode explicitly: pin the producing
Flow, terminal and eligible outcomes, then select an accepted Run. Its result is
frozen as Incoming data without copying it into Issue classification. Manual and
automatic recovery retain that original result and producer identity.

For trusted Delivery, choose **Server action** and **Publish candidate**.
Select the installed Project target and review its receipt result. Connect the
candidate revision, bundle and manifest explicitly. In **Step code**, select the
read-only source and **Accepted candidate from another step**, naming the original
implementation step and its accepted outcome. This binds the publication resource
to the candidate without allowing source changes. Under **Publication inputs**,
select the expiry paths for the accepted validation and review and the path to
the PR title and summary. The expiry paths must come from the accepted Build
proofs for review and validation. Both proofs must belong to the candidate being
published. A new PR write must happen before both expiries. The publisher can
still look up an existing PR within the original attempt.
If the Flow should branch on a publication conflict or rejection, add a failure
result and select it for that event under **Publication inputs**. Add a graph
route for each selected result. The example supplies both routes.

Use **Review required access** to see the selected target's adapter, network
hosts and logical credential profile before applying them to the draft. Review
the step request against the Project access policy before publishing. Keep
Delivery credentials scoped to the trusted action.

To show accepted results on the Issue, edit the step's **Expected result**
and use **Show on Issue**. The Ticket delivery example includes a card with the
retained specification manifest and bundle, and a card with the accepted
review's Build report. To edit either card, choose **Custom**, select the
conclusion field and choose the exact result fields under **Artifact links**.
Use **Specifications** for Project documents and **Code review** for an
attached Issue review. Each link follows its resource's own access rules.
For the successful **Publish candidate** outcome, choose
**Pull request** and use a Delivery receipt that requires the review URL. The
card links to the original Run and appears only after trusted Delivery has
confirmed a PR and the viewer can read its repository.
The link opens the PR in the forge. Review the retained head and target branch,
then merge there under the repository's branch policy, including for production
branches. `delivered_for_review` records PR publication. The forge records merge,
and any Issue status or label updates follow their separately configured rules.

In the Run, **Node attempts** shows which step stopped and whether it can be
retried. Open an attempt to see which accepted step results, admitted Work
inputs and kinds of Context it received. Before responding to a pending human
decision, **Run commands** lists the accepted results that reached that request.
The result digest distinguishes repeats of the same producing step. These views
omit private bodies, attachment handles and credentials.
**View stop details** opens the retained cause and usage for that
attempt. When a stop was observed after the deadline, the Console shows that
timing separately from the recorded cause. If a Build stops before its
verified usage is available, the affected attempt shows that wait reason until
the stop is settled. Pending approvals are available
through the Run's operator actions; ordinary Builds and validation evidence
remain under their own Run records.

Open the returned Run and inspect admission, node input/result records, linked
ordinary Builds and any separate delivery receipts. A blocked/unknown prerequisite
or waiting state is not successful execution. Restart uses original inputs and
accepted results, not the latest documents or Profile defaults. To stop new work,
disable the Configuration/Source; cancelling an admitted Run is a separate command.

In draft validation, a **Step N · Executor** blocker selects that graph step and
focuses its AI executor or installed-command section. Navigation uses focus rather
than a route-building click, so an unfinished connection retains its original
target and no pipeline definition is changed. The graph's step picker remains an
independent way to open the step settings.

A permission marked **Saved request value** is retained outside the current
suggestions, not proven unavailable: catalogs are paginated, and path/command/output
suggestions depend on the selected permission ceiling. Do not remove such values
solely because of this hint. Authoritative unavailable-permission errors identify
the admission, execution or step-access section and offer recovery guidance.
Selecting an installed publication target precedes access review; an unselected
example action never supplies a plugin grant. Previously added example grants
remain explicit operator requests and are not silently removed.

See [migration and rollback](../reference/factory-pipeline-authoring-migration.md)
before upgrading. The [manual qualification guide](../testing/manual-factory-authoring.md)
records actual clean-state execution, isolation and recovery commands and their
scope. The optional [development stand example](local-stand.md#default-two-stage-triage)
uses the same contracts; it is not a prerequisite for this procedure.

## Delete Factory authoring definitions

Open a published Flow and choose **Delete pipeline**, or a Configuration and
choose **Delete configuration**. Confirm the named resource, current version and
identity. The command uses the reviewed current-version precondition and one
security-scoped replay key. Deleted identities disappear from current discovery;
new publications/Configuration admission are rejected. Exact versions and existing
Runs remain readable, and active executions retain their original inputs.

A Flow used by a current Configuration cannot be deleted. Remove that Configuration
or publish it with another Flow first. Deleting a Configuration never cascades into
its shared Flow. A concurrent version change requires refresh and a new confirmation;
a lost acknowledgement can replay the original intent. **Discard draft** only
closes the unpublished in-memory editor.

Deletion remains available when execution capability discovery is unavailable;
the ordinary server-side delete authorization still applies. Removing an older
definition preserves unrelated in-memory pipeline, Configuration and Work drafts.
After successful deletion, keyboard focus returns to the corresponding Flow or
Configuration list heading. Abandoning confirmation returns focus to its original
delete button.

A fresh admission checks every Flow identity in the pinned closure, including
when an older enabled Configuration version is selected by a manual request or
Source. Moving the current Configuration to another Flow does not keep the removed
Flow launchable through old versions. Sources retain their exact target until
explicitly republished. Fresh Flow publication also rejects removed subflows,
including references retained in an open draft. Exact historical reads and
replays of already accepted admissions/publications remain available.
