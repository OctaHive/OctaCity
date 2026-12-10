# Task 12.5 — ordinary-stand environment qualification

## Scope and execution boundary

The existing `test_console_authors_triage_and_delivery_without_api_pipeline_preparation`
journey now exercises compatible and incompatible verifier updates on its own
disposable ordinary stand. Project fields, Issue, triage, Delivery, manual Profile
choices and publications are authored through Console controls. HTTP outside the
Console is read-only observation. A test-only command in the existing native test
module delegates technical catalog replacement to the normal installer/preflight;
it does not publish business definitions or create an alternative execution path.

Run A is admitted with installation A and waits for a manual Profile choice.
Installation B rebuilds the verifier program while preserving its logical contract
and ordinary Build. Run B starts from the unchanged published Configuration,
executes that rebuilt verifier, reaches the next manual choice, and is cancelled
before provider publication. A resumes with its original verifier. Installation C
changes the verification timeout policy; Console previews, cancels, reopens and
applies the dependency review, then normally publishes Flow and Configuration v2.
Preview/application must leave Runs, Issue and its classification unchanged. A
then completes using its original deferred candidate verifier and admitted Issue
snapshot. Only A may create the authorized test draft PR.

## Behavioral Red/Green

All Cargo commands below ran with
`CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0`.

```sh
PYTHONPATH=tools:tools/tests python3 -m unittest test_factory_delivery_setup.FactoryDeliverySetupTests.test_native_journey_tooling_updates_preserve_contracts_until_explicit_policy_change
PYTHONPATH=tools:tools/tests python3 -m unittest test_factory_stand_native_cleanup.FactoryStandNativeCleanupTests.test_tooling_update_uses_the_installed_inputs_and_existing_atomic_update_owner
cargo test --locked -p octacity-server-application --lib project_text_intake_resolves_installed_dependencies_and_replays_the_original_run
cargo test --locked -p octacity-server-application --lib issue_execution_publisher_freezes_logical_dependencies_through_text_intake
cargo test --locked -p octacity-server-application --lib command_compilation_uses_the_admitted_rebuild_without_republishing_the_flow
```

- Catalog-update fixture: Red was the missing rebuild API. Green verifies B has
  the same logical contract and different exact program, C changes the policy
  fingerprint, earlier programs survive, and input/model settings are untouched.
- Update-owner wiring: Red was the missing update entry point. Green verifies the
  normal atomic update command and expected-configuration fence, staging of the
  regenerated catalog, and preservation of the original installed file. The unit
  fixture supplies its own artifact producer, so it does not require POSIX host
  ownership on Windows; actual installer ownership enforcement is unchanged.
- Public text intake: Red rejected a logical execution binding as
  `InvalidFactoryAdmission`. Green freezes A, admits B from the unchanged
  Configuration after catalog replacement, and replays the original A request
  without substituting B.
- Public Issue execution publisher: Red returned bounded
  `execution_contract_unavailable` because its separately constructed text intake
  had no catalog. Green wires that real ingress to the shared resolver and checks
  the retained Run package through authorized Issue execution.
- Public command compilation: the corrected-ABI native attempt registered B's
  exact verifier call but failed before creating its ordinary Build. A focused
  regression retained the same published closure, resolved its command to B and
  observed `Invalid` from `compile_factory_command_task` in 0.01 seconds. Green
  compiles B using `FlowBuildIntent::admitted_binding` and still compiles A from
  its original retained package. Compilation had mistakenly checked outputs
  against `node.build()` in the unchanged publication. The shared verified-intent
  accessor now owns that lookup; no validation or access bound is removed.

The native journey exposed the ingress omission before any Delivery publication.
The fix shares the existing admission resolver across manual/Source and text/Issue
intake; it introduces no schema, endpoint, migration or independent snapshot store.
Subsequent early native attempts identified stale test controls (choice display
label, candidate deliverable kind, replacement of existing task instructions, and
the specification author's write/capture scope, and opening Profile choices
after their journal record exists). Those driver failures are not counted
as evidence that environment migration works, and created no PR.

## Integration checks

Observed on macOS ARM64, 2026-11-20:

- Python tools: **728 tests**, 48 environment-dependent skips after the base fix
  (the earlier integration run passed 727 with 47 skips). Final affected
  installer/cleanup suites: **37 tests**, one skip, after the portable fixture fix.
- Application: **29 text-intake**, **7 execution-resolution**, and **26
  Issue-execution** tests passed. After the native command correction, all **66
  command** tests passed, including retained compilation/output/materialization
  and deployment guards.
- Console: **1324 Vitest tests / 149 files**, plus **47 script tests** passed.
- Affected ordinary Factory setup/definition browser journeys: **14 passed**,
  including EN/RU and narrow layouts. These use bounded fixtures and do not
  substitute for the native journey below.
- Workspace Clippy, all targets/all features with warnings denied, passed.
  Rust formatting, architecture (**64 packages / 264 edges**), TypeScript,
  ESLint and Prettier passed.

```sh
python3 -m unittest discover -s tools/tests
PYTHONPATH=tools:tools/tests python3 -m unittest test_factory_delivery_setup test_factory_stand_native_cleanup
cargo test --locked -p octacity-server-application --lib project_text_intake
cargo test --locked -p octacity-server-application --lib execution_resolution
cargo test --locked -p octacity-server-application --lib issue_execution
cargo test --locked -p octacity-server-application --lib factory::commands
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
python3 tools/check_architecture.py
pnpm --dir ui test:unit
pnpm --dir ui exec playwright test tests/browser/factory-setup.spec.ts tests/browser/factory-definitions.spec.ts
pnpm --dir ui typecheck
pnpm --dir ui lint
pnpm --dir ui format
```

Documentation-only edits have no executable Red/Green behavior; OpenSpec and
whitespace checks validate those edits. Full Linux/Windows native qualification
and the entire Rust test workspace were not run locally; affected application
tests and all-target Clippy were run instead.

## Native run and retained evidence

Command (the input file is private and contains credential paths, never token
contents):

```sh
OCTACITY_TEST_FACTORY_STAND_UI_INPUT=/absolute/private/native-input.json \
  PYTHONPATH=tools:tools/tests python3 -m unittest \
  test_factory_stand_native.FactoryStandNativeTests.test_console_authors_triage_and_delivery_without_api_pipeline_preparation
```

The verified native bundle and Console were built from
`c2a2ffe78b3ef959e39ac634295a4bcfc6f6f17f`. The final Server was built through the
standard staged builder from that base plus the uncommitted ingress and command fixes above:
source patch SHA-256
`910f8e934745bd1501e7dc27382d7ea0cc0aa5de71ee27150c9e845574876407`, image
`sha256:7c26a836fee85371e98602a22989eac4272ad515421aa19b8a0202aa9318732f`.
This is explicitly a base-plus-patch qualification, not a claim that the clean
base already contains those fixes. Temporary probe files were restored from the
base before overlaying this final source patch, so the staged image also contains
no diagnostic instrumentation.

The journey writes private `compatible-tooling-runs`, `installation-compatible`,
`installation-incompatible`, `dependency-preview`, `dependency-publication`,
`deferred-original-verifier`, `delivery-records` and `confirmed-delivery` JSON
evidence. These include the actual Run/Configuration identities and exact
tool/task/Build comparisons. Raw traces, model results and credentials stay out
of this repository.

### Initial native outcome: blocked before model execution

The first journey reaching the B Build ran for 471.274 seconds. Triage completed and saved
all eight selected fields. Delivery Flow and Configuration v1 were published
through Console controls. The compatible B update completed through the normal
atomic installer. Both Delivery Runs were admitted against the same unchanged
Configuration `8fa2d04d-7002-4221-bc51-470a5e7e2e83`, version 1:

- A: `782a62d8-ef87-4c39-ac7e-90600485b24a`, before the update, waiting for its
  manual protected-test Profile choice.
- B: `79d5b9b3-251f-400d-9fe1-854050f0b152`, after the update. Its protected-test
  Build `14ae91e9-0d25-5d45-88b1-8460a72838f8` failed during preparation.

The retained Agent diagnostic identifies the prerequisite failure:

```text
octa-runner violated its protocol: stdout closed before hello
/opt/octacity/octa/octa-runner: /lib/aarch64-linux-gnu/libc.so.6:
version `GLIBC_2.39' not found (required by /opt/octacity/octa/octa-runner)
```

The pinned released Octa Linux ARM64 executable cannot start in the current
Bookworm-based Delivery/UI guest. This happened before inference, protected
baseline verification or PR publication. It is an environment/packaging blocker,
not a successful native Red/Green for migration. The bounded verifier-call wait
then expired; no baseline call was available to compare.

That attempt did not verify actual B verifier execution, resumption of A, the
incompatible C review/publication or final draft PR. No PR was created. It was
not counted as successful qualification; task 12.5 remained unchecked.

Private diagnostic evidence, installation output, Job events, Run identities and
the browser trace were retained under
`/tmp/octacity-12-5/native-abi-blocker/`. The test's own disposable services,
volumes and host root were removed by its existing cleanup owner; its temporary
image aliases were restored. The operator's retained stand data was not used.

### Authorized ABI correction

The user authorized fixing the official guest base and finishing the same
journey. The added Docker regression mounts the unchanged packaged Linux ARM64
Octa release read-only, disables networking, runs `octa-runner capabilities`, and
compares the returned document with the packaged capability manifest. Red on the
old guest was the exact loader error above. The initial probe used an unsupported
`--version` flag; the final regression uses the runner's documented capability
command, and was rerun against both images.

Green uses official `node:24.21.0-trixie-slim` with index digest
`sha256:173f125896c3b47ddf056734c7ea789d04595a6a08769a8f78e0df642781fb66`.
Registry metadata identifies its Linux ARM64 manifest as
`sha256:f78037e2794cbe13ccef68c8a3cdca5c263c27ff6d747617cb87206daf4d12a0`.
The [official Node image documentation](https://github.com/nodejs/docker-node/blob/main/README.md#nodetrixie)
documents this Debian variant. Node, pnpm, Rust and Octa versions remain unchanged;
there are no patched executables, loader overrides or copied host libraries.
The central input validator now requires this base alongside the existing Node
version pin. The resulting ordinary UI-verification image is
`sha256:124e2d380a2008f03b237ed46fd580fb2cab3f5690a49bfec568b880cd4ddefb`.

```sh
OCTACITY_TEST_DELIVERY_UI_IMAGE=<old-or-new-content-pinned-image> \
  OCTACITY_CONTRACT_OCTA_RELEASE_ROOT=<verified-native-root>/octa \
  PYTHONPATH=tools:tools/tests python3 -m unittest \
  test_factory_delivery_ui.FactoryDeliveryUIBuildTests.test_ui_guest_runs_the_packaged_octa_runner
```

Observed Red: old image exits 1 with missing `GLIBC_2.39`. Observed Green: new
image exits 0 and returns the exact capabilities. All six existing UI-image tests
passed with the real new Docker image, including offline derivative building and
CA trust. The input-validator/gateway/UI fixture suites passed 39 tests with
three explicit image-dependent skips before this opt-in run.
The existing offline browser integration also passed on that image, executing
Chromium against real React/generated contracts with read-only prepared source,
checking both assertion failure and success. The complete 728-test tools suite
then passed, with 48 explicitly unavailable native/service/image cases skipped.

```sh
OCTACITY_TEST_DELIVERY_UI_IMAGE=<new-content-pinned-image> \
  PYTHONPATH=tools:tools/tests python3 -m unittest \
  test_delivery_ui_environment.DeliveryUIEnvironmentTests.test_native_browser_checks_run_offline_with_readonly_prepared_sources
```

The full ordinary-stand A/B/C journey was rerun against this verified base;
its final outcome is recorded below.

The follow-on command diagnosis used only the disposable stand. Temporary,
tagged Server probes isolated the failure to command compilation. They were
removed before the final build. A temporarily paused browser worker was resumed;
the existing cleanup removed its stand and restored image aliases. That
diagnostic attempt, which also briefly reloaded the diagnostic Server, is not
counted as the unmodified final journey.

### Final native Green

The unchanged existing journey passed on 2026-11-20: **one browser case passed
in 7.0 minutes**, with ordinary setup and cleanup included in the **548.233-second
Python test**. It authored triage and Delivery through Console controls, saved
all eight selected Issue fields, and reached a confirmed provider publication.
No API-prepared business pipeline or manual diagnostic intervention was used in
this successful run.

Both A and B used Configuration `34194c3e-45f3-4f9b-9fb8-d8ff2fb8cab0`, v1,
without a Flow/Profile/Configuration edit between their admissions:

- A: `0c9bbf08-7715-4782-badf-990a92ab407d`, admitted before B was installed.
- B: `af2b9140-877b-4bef-82c3-17621783f60a`, admitted after the compatible rebuild,
  completed its baseline, reached the manual implementation choice, and was
  cancelled without publication.

The actual baseline calls retained different tools and task digests under the
same logical contract and the same ordinary Build Configuration
`82a36733-174d-4d27-baef-1fe51d0008ae`, v1. SHA-256 prefixes below are abbreviated;
the complete references are in the retained JSON evidence.

| Binding | Tool digest prefix | Task digest prefix |
| --- | --- | --- |
| A baseline, executed after B installation | `1b3e10c45113` | `1506bbc14207` |
| B baseline | `21d6bf31ae34` | `ffbd30b25986` |
| A candidate verifier, executed after C publication | `2421706989bb` | `34962a130b7e` |
| C candidate verifier, declared in the new publication | `5e780a294900` | `bb6c8262e860` |

For C, Console preview/cancel/reopen/apply made no publication or Run request and
preserved the exact Issue. Normal publication then created Flow
`1f2f981f-323b-47c0-9bbe-1bd522b537f9`, v2, and Configuration v2 of the same
configuration identity. Issue classification, planning, content and snapshot
policy were preserved. The driver verifies HTTP 201 plus editor closure for
updates; earlier driver attempts had incorrectly waited for a success message
inside an editor that had already closed after successful version publication.

A then resumed using its retained v1 package. Implementation and independent
review were accepted, protected validation passed, and `publish_pull_request`
completed with `published`. The four selected isolation boundaries used four
different ordinary Builds. The late candidate verifier exactly matched A's
original tool/task/Build references, rather than C's current declaration. A's
admitted Issue snapshot and published Configuration v1 remained byte-for-byte
equal to their earlier API values. This native case checks deferred root-Flow
execution; nested/retry/store race contracts retain their earlier task 12.2
coverage.

Exactly one authorized test [draft PR #9](https://github.com/OctaHive/OctaCity/pull/9)
was created. A read-only GitHub verification confirmed it was open, unmerged and
`draft: true`, based on `main` at
`cd3f6202b0c3171f67725aee5e23cc224413974c`, with head
`73cea2e979d68898ae87781ac169955789c3330d`. Its two files contain the requested
marker and a standalone POSIX regression test. The Issue showed the trusted PR
link. It was not merged or closed.

Final evidence is retained privately under
`/tmp/octacity-12-5/final-evidence/`, including all named JSON records and stand
logs. The successful test removed its own services, volumes and native state and
restored prior local image aliases. Task 12.5 is complete; all 71 change tasks are
checked. The working-tree changes have not been committed.
