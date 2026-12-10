## Why

Independently authored pipelines must cooperate through canonical Issue fields and immutable reviewed inputs. Tasks 1–11 deliver that path, including universal selected-field filling, ordinary UI authoring and reviewed admission/lifecycle controls.

The current follow-up removes unnecessary pipeline maintenance after compatible execution-environment updates. A CA/tooling fix should serve new Runs of the same logical pipeline contract without manual profile/command replacement, while admitted executions retain their exact dependencies and incompatible transitions remain explicit.

## What Changes

- Keep Project definitions as the source of supported field types, choices, bounds and ordering. Priority, component, type and size remain built-in; supported custom text/choice/boolean/integer/date fields require no semantic-role registration. Defaults are configuration, not pipeline code.
- Add **Fill Issue fields** to an ordinary agent step. The operator selects fields once; their stable identities and exact catalog definitions generate the agent's typed field form and the server's permitted write set. Required/optional flags use existing controls. No source-path picker, separate result schema, target mapping or manually authored apply step is required.
- After a successful accepted field-form result, reuse the common trusted Issue writer for atomic values, per-field provenance, applicability/conflict checks and scoped receipts. The model supplies values, not the Issue identity, permissions or arbitrary write targets. Omitted optional fields stay unchanged; invalid or missing required values reject the selected application.
- Leave arbitrary result-to-Issue import/transformation, nested-source mapping, multi-source merge and clear-operation editing outside this change. Existing Flow input projections, admission value conversions and explicit pipeline-to-pipeline accepted-result inputs remain current capabilities, not a new Issue mapping feature.
- Keep consumers explicit: select direct Issue fields, local aliases, existing admission/evidence checks and ordinary gate conditions. Familiar names or values confer no authority. Freeze selected values, definitions, materials and policy decisions once at admission.
- Keep triage and Delivery as optional declarative templates over the same Flow mechanisms. Reuse existing typed parameters, gates, trusted observations and input/transaction owners; build no new workflow engine, policy framework or mapping language.
- Support CI/CD report -> agent analysis -> selected Issue fields through existing accepted inputs, including configured failed-test routes. Existing provider-neutral Decision Signal nodes can choose a branch before/after analysis through installed JEV/OpenAI adapters; add no provider-specific field-write behavior, new adapter or live-provider experiment.
- **BREAKING:** There are no released old publications requiring support. Replace affected fixed-slot formats, obsolete examples and fallback encodings; update development fixtures without legacy adapters or dual readers. New-model history, immutable snapshots and exact replay remain correctness requirements.
- Qualify through the common UI with an unrelated CI-analysis pipeline using arbitrary Project fields, then adapt the existing triage/Delivery journey. Preserve isolated tests, independent review and trusted publication with proportionate focused checks.

## Capabilities

### New Capabilities

None. Extend existing owners and editors.

### Modified Capabilities

- `server/factory-work-collaboration`: canonical selected-field completion, guarded application, attribution/applicability and owner-scoped materials.
- `server/dark-factory`: agent field forms, ordinary accepted inputs, Issue snapshots, configurable conditions, Decision Signal composition and admission-time execution-environment resolution.
- `server/factory-triage-preset`: optional triage template selecting Issue fields rather than fixed roles/result mappings.
- `server/factory-ticket-delivery-preset`: configurable Delivery template over snapshots, existing gates and trusted validation/publication.
- `server/rest-control-plane`: one closed selected-field/form-result contract, authoritative Project capability discovery and safe logical-versus-resolved execution dependency review.
- `ui/operator-console`: one field selector and automatic typed form, direct consumer settings, ordinary template authoring and explicit incompatible dependency updates with a draft preview.

## Impact

Update current Issue field/provenance and PostgreSQL contracts, agent result acceptance and trusted save integration, template/stand configuration, REST/generated clients and existing Console forms. Reuse one value store and authoritative validation path. Manual result-to-Issue mapping APIs/editors, a new write-capable agent tool, arbitrary nested Issue JSON, automatic merge/deployment and new provider integrations are outside scope.

The predecessor delivery change is archived. Completed tasks/reports retain their historical scope; sections 1–12 are implemented, with ordinary-stand evidence in [verification-12.5.md](verification-12.5.md). There is no backward-compatibility requirement for development formats. Use focused behavioral Red/Green at each changed boundary and broader affected regressions at integration completion, not repeated full-workspace checks for every slice.

## Follow-up: admission usability and pipeline deletion

Provide reviewed admission defaults, visible control labels/explanations, advanced manual overrides and compact additive filters in the existing editor. Add confirmed deletion of Factory Flow/Configuration authoring identities while preserving immutable execution history and preventing future use. Reuse existing policy, authorization and mutation mechanisms; add no business-role inference or new workflow engine.

## Follow-up: compatible execution environments without pipeline republishing

Published Factory pipelines select logical executor/command contracts and their supported compatibility major, independently of a concrete environment image or implementation build. A trusted compatible environment update SHALL serve new Runs of the same published Flow/Configuration without editing steps, reselecting profiles/commands or republishing either definition. Resolve and retain concrete execution dependencies once when the Run is admitted; existing Runs, their retries, nested execution and replay keep their original resolution.

Compatibility concerns the selected inputs/results, evidence semantics, required capabilities and authorized bounds, not an image digest or a version-label guess. An added CA package or internal rebuild within that contract is compatible. A different contract major, an incompatible schema/protocol or additional logical access requirements needs explicit review and new publication. Keep operator-selected profile settings and business inputs unchanged. The Console's **Update pipeline dependencies** action previews only such explicit contract transitions; routine image maintenance does not require it.

Reuse installed capability/contract discovery, admission and retained execution packages. Add no general package manager, replacement graph, per-step image selector, compatibility adapter or parallel resolution service. Completed tasks 1–11 describe the delivered baseline; section 12 implements this correction. The earlier proposal to mass-rebind every physical installation revision is superseded.
