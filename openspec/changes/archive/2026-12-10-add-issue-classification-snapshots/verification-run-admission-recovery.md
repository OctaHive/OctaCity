# Run cancellation and Issue publication recovery — 2026-11-21

## Regressions and observed Red/Green

- `node_build_executor_cancellation_retains_unavailable_consumption_without_parsing_results`:
  stopped ordinary Jobs with missing aggregate usage previously returned `Waiting`.
  The executor now returns a confirmed stop with explicitly unavailable accounting.
- `cancellation_of_stopped_jobs_retains_unknown_usage_and_releases_run_capacity`:
  Red retained no stop receipt. Green closes the Run, keeps unknown consumption,
  dispatches no successor and survives restart/replay. The existing measured-usage
  path remains Green. The same contract passed against disposable PostgreSQL for
  both complete and incomplete accounting, including retention cleanup.
- `blocked_issue_publication_retains_the_run_limit_reason_without_creating_a_run`:
  Red returned a generic admission conflict. Green retains a pending request with
  the transactional active/maximum Run count; subsequent reads have the same
  explanation and no Work/Run was created for the blocked request.
- `admitted_issue_execution_clears_blockers_and_ignores_late_failed_publication`:
  Red retained an earlier blocker after association. Green makes admission win
  both earlier and late observations. PostgreSQL additionally passed restart,
  monotonic observation and security-partition checks without changing Issue
  revision or sealed input bytes.
- `active_run_limit_keeps_the_admission_conflict_contract`: Red classified the
  new specific reason as unavailable. Green preserves the ordinary conflict
  contract outside the Issue-specific pending-publication adapter.
- `issue_execution_http_pending_response_does_not_abort_the_owned_publication`:
  Red returned 202 and cancelled preparation that took longer than HTTP's wait.
  Green returns 202, lets the leased publication complete under the existing
  Project input deadline, and exposes the admitted association on a later GET
  without a second publication command.
- UI regressions were Red without a visible capacity reason in confirmation and
  selected history, or with zero-looking cancelled usage. Green shows the exact
  active Run limit and explicitly unknown consumption.

## Validation

Commands used `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
CARGO_INCREMENTAL=0` for Rust. Focused results:

| Boundary | Result |
| --- | --- |
| Application Issue execution tests | 108 passed |
| Fenced cancellation contract | 2 passed |
| Ordinary Build cancellation with missing usage | 1 passed |
| Admission error classification | 1 passed |
| HTTP Issue execution contracts | 15 passed |
| Disposable PostgreSQL diagnostic persistence | 1 passed |
| Disposable PostgreSQL cancellation/restart/retention, two accounting cases | 1 passed |
| UI Issue executions and Run summary | 36 passed |

Clippy passed with `-D warnings` for the affected Factory, store, application,
PostgreSQL and REST libraries. TypeScript, targeted ESLint/Prettier, production UI
build and frontend architecture/bundle budgets passed. Rustfmt and whitespace
checks passed. Documentation-only changes have no executable TDD behavior.
The owned disposable PostgreSQL container was removed after verification.

## Operator stand publication

The existing Delivery was updated through ordinary management validation and
versioned publication: four exact AI profiles at v2, root Flow v3 and existing
Configuration v2. All eight agent/command bindings now carry installed logical
execution contracts. Both Flow and Configuration validation returned no errors.
Issue snapshot, routes, source selection and projections were preserved; no
pipeline-name matching or automatic legacy migration was introduced in production
code. Subsequent compatible environment updates resolve at new Run admission.

The old Run's cancellation command was accepted by the running server, but that
older binary still waits for missing aggregate usage. Final live cancellation and
new-Run execution require installing these source changes through the normal
committed-source stand update; they are not certified by the publication review
or the isolated regression tests above.

## Late preparation failures after HTTP acknowledgement

The completion observer now runs inside the detached publication task, so errors
and the publication deadline are recorded before its result can be discarded.
The existing Issue request retains `failed` with a closed public failure code and
trusted observation time. Provider errors, private paths and credentials are not
copied. Timeout/admission ambiguity retains the original request identity: refresh
or replay it before considering another launch. A retained association wins a
late error and clears older observations. Missing diagnostic storage is reported
with a safe failure class and request correlation in server logs.

The HTTP notification-controlled error test was Red after 202 because GET never
returned a blocker. Green returns `failed / invalid_request`. The paused-time
HTTP deadline test was independently Red with no retained reason; Green returns
`failed / timed_out` after advancing the original publication bound. The UI
history tests were Red with the generic pending text and now show the specific
cause after a read-only refresh. The real request-store diagnostic adapter also
passed sealed-input preservation, wrong-Issue rejection and admission-wins checks.

Focused regression results: 27 HTTP execution tests, 109 application execution
tests and 23 UI execution tests passed. The PostgreSQL restart/scope/monotonicity
test passed for Run limit, invalid-input failure and timeout observations against
a separate disposable service. No additional table, queue, pipeline preset or
provider-message parsing was introduced. Completion diagnostics remain an internal
application port; HTTP owns timing and acknowledgement, while the existing request
store owns persistence and association races.

This follow-up changes source code and documentation only. It does not certify
installation on the operator stand or completion of the previously stuck Run.

Final follow-up checks: affected Rust packages passed Clippy with all features,
all targets and `-D warnings`; the production server binary also passed Clippy.
TypeScript, ESLint, Prettier, Rustfmt and whitespace checks passed. The production
UI build passed its existing architecture and bundle budgets. Failure rendering
uses one shared status component for confirmation/detail/history and typed
translation keys, without a duplicate failure-to-message lookup table. The owned
PostgreSQL service was removed after verification.

Reproduce the delayed-error/deadline Red/Green boundary with:

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-api-rest --test v1_handlers issues::executions::preparation
pnpm --dir ui exec vitest run src/features/issues/IssueExecutions.test.tsx
```

## Repeated resume during owned preparation — 2026-11-21

The regression uses real HTTP handlers, Issue publication, Project text intake and
in-memory persistence, with only VCS resolution held behind a notification. The
initial POST returns 202 while the first owner is blocked. An identical POST with
the original confirmed inputs and idempotency key must return the same pending
request without a failure. Red retained `failed / conflict` on this second POST.
Green returns pending without that false failure; releasing VCS admits the original
request, and subsequent replay returns the same Work/Run association. The public
Factory discovery query verifies exactly one Run and its corresponding Work ID.
No new execution is created on resume. Genuine changed-input conflicts still use
the ordinary conflict path; both memory and PostgreSQL use the shared lease rule.

The Russian operator guide now distinguishes an in-memory confirmation from
read-only server history: leaving or reloading the Issue card loses the local
continuation. Inspect another Run in a separate tab; history refresh does not
resume preparation. Exact API replay requires the retained original body,
`If-Match` and `Idempotency-Key`, rather than a reconstructed key.

Red/Green command (first failed on the false conflict, then passed):

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-api-rest --test v1_handlers resuming_owned_issue_preparation
```

HTTP regression command (28 passed):

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-api-rest --test v1_handlers issues::executions
```

Additional regressions passed: 29 Project text tests and 109 application Issue
execution tests. Reproduce with the same Rust profile environment:

```sh
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-application --lib project_text
CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test --locked -p octacity-server-application --lib issues::tests::issue_tests::execution
```

Clippy passed for store, application, PostgreSQL and REST with all features, all
targets and `-D warnings`; Rustfmt and whitespace checks also passed. No UI source
or public response schema changed in this follow-up. Documentation-only edits were
reviewed against the existing in-memory confirmation behavior; executable TDD does
not apply to those edits. The operator stand was not updated by these checks.

## Preparation generation fencing — 2026-11-21

The two-generation HTTP regression was Red with a stale `failed/conflict`; Green
preserves the healthy owner and admits one original Work/Run, including a late VCS
failure. The independent PostgreSQL regression was Red because the stale update
was Applied. Green rejects old-generation errors/timeouts while retaining the
new owner's actual diagnostic across restart.

The implementation shares the existing journal reservation lock with diagnostic
writes. It adds neither schema migrations nor public response fields. Detailed
scenarios and reproducible Red/Green commands are recorded in the
[testing guide](../../../../docs/testing/manual-factory-authoring.md#preparation-generation-fencing--2026-11-21).

Validation passed: 29 HTTP, 109 application Issue and 29 Project text tests;
Clippy with all features/all targets for affected crates and server; Rustfmt and
whitespace checks. The expanded PostgreSQL run passed 37 tests, with two existing
historical-schema fixture failures caused by the missing `deleted` column before
Issue publication. Names and evidence are recorded in the testing guide above.
The owned disposable database service was removed. No operator stand update or
new live Delivery execution is claimed by this source-level verification.

## Early resumed errors before lease ownership — 2026-11-21

The new HTTP regression was Red because a delayed early access failure after 202
was silently discarded as generation zero. Green retains its actual reason in
the original Issue request without admitting Work/Run. Preparation now separates
Unknown, Absent, Observed and Owned; the initial scoped observation precedes
background execution, and both storage adapters apply the same pure fence policy.
The scoped journal read adds no mutation, new table or public response field.

The [testing guide](../../../../docs/testing/manual-factory-authoring.md#early-failure-during-resumed-preparation--2026-11-21)
contains the scenario and reproducible Red/Green command. The operator guide and
technical recovery contract describe early failures and lost local continuation.

Validation passed: 30 HTTP execution tests, 109 application Issue tests and 37
PostgreSQL contracts; Clippy for affected packages and the server with all features
and targets; Rustfmt and whitespace checks. The two known historical-schema
fixtures were explicitly skipped as documented in the testing guide. The fix
changes source only; no operator stand installation or live Delivery run is
claimed by these tests.

The 29 Project text intake regressions also passed. The owned disposable database
service was removed after verification; the operator stand was left unchanged.
