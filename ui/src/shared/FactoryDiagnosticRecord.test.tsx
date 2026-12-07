// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, expect, it } from 'vitest';
import type { components } from '../../.generated/api/schema';
import { triageCompletion } from '../../tests/fixtures/factoryTriage';
import { DiagnosticRecordDetails, SafeFactoryMetadata } from './FactoryDiagnosticRecord';

afterEach(cleanup);

it.each([
  ['baseline_failure', 1, 'The same check failed on the original revision.'],
  ['environment_failure', 127, 'The execution environment could not complete this check.'],
] as const)(
  'shows the retained %s in the Delivery step details',
  (blocker_reason, exit_code, reason) => {
    const record: components['schemas']['FactoryNodeCompletionDiagnostic'] = {
      ...triageCompletion('eligibility'),
      node_key: 'implementation_result_gate',
      outcome: 'blocked',
      output_schema: {
        identity: 'factory.review-environment',
        version: 'v2',
        digest: 'a'.repeat(64),
      },
      public_result: { status: 'environment_unavailable', raw_output: 'unprojected-output-canary' },
      check_diagnostics: {
        command_status: blocker_reason === 'baseline_failure' ? null : 'environment_unavailable',
        public_check_failures: [{ command: 'project test', exit_code, blocker_reason }],
      },
    };
    render(<DiagnosticRecordDetails item={{ kind: 'node_completion', record }} />);
    expect(screen.getByText('project test')).toBeTruthy();
    expect(screen.getByText(`Exit code: ${exit_code}`)).toBeTruthy();
    expect(screen.getByText(reason)).toBeTruthy();
    expect(screen.queryByText('unprojected-output-canary')).toBeNull();
  },
);

it('shows unpriced monetary metadata while excluding unrelated private members', () => {
  render(
    <SafeFactoryMetadata
      value={{
        cost_micro_units: {
          status: 'unknown',
          known_micro_units: 7,
          private_payload: 'private-cost-canary',
        },
      }}
    />,
  );
  expect(screen.getByText('unknown')).toBeTruthy();
  expect(screen.getByText('known micro units')).toBeTruthy();
  expect(screen.getByText('7')).toBeTruthy();
  expect(screen.queryByText('private-cost-canary')).toBeNull();
});
it('renders safe profile selection metadata without unknown instruction or provider content', () => {
  const reference = { project_id: 'project', id: 'profile', version: 1, digest: 'a'.repeat(64) };
  const record: components['schemas']['FactoryProfileSelectionProjection'] = {
    id: 'b'.repeat(64),
    input_digest: 'c'.repeat(64),
    flow_run_id: 'flow',
    cycle_id: 'cycle',
    node: 'custom-stage',
    generation: 0,
    predecessor: null,
    control_id: null,
    pending_control: null,
    method: 'manual',
    policy: null,
    rules: null,
    signal: null,
    role: reference,
    candidate: null,
    profile: null,
    runtime: null,
    model: null,
    thinking_level: null,
    selector_error: null,
    recovery: null,
    started_at: 1,
    deadline: 100,
    superseded: false,
    eligible_candidates: [{ candidate: 'custom-profile', profile: reference }],
    builds: [],
  };
  render(
    <DiagnosticRecordDetails
      item={{
        kind: 'profile_selection',
        record: Object.assign(record, {
          instructions: 'private-instructions',
          provider_payload: 'private-provider-content',
        }),
      }}
    />,
  );
  expect(screen.getByText('manual')).toBeTruthy();
  expect(screen.getByText('custom-stage')).toBeTruthy();
  expect(screen.getByText('custom-profile')).toBeTruthy();
  expect(screen.queryByText('private-instructions')).toBeNull();
  expect(screen.queryByText('private-provider-content')).toBeNull();
});

it.each(['v2', 'v3'])('renders public Triage eligibility %s without private context', (version) => {
  const eligibility = triageCompletion('eligibility');
  eligibility.output_schema.version = version;
  render(
    <>
      <DiagnosticRecordDetails item={{ kind: 'node_completion', record: eligibility }} />
      <DiagnosticRecordDetails
        item={{ kind: 'node_completion', record: triageCompletion('classification') }}
      />
    </>,
  );
  expect(screen.getByRole('heading', { name: 'Project assessment' })).toBeTruthy();
  expect(screen.getByRole('heading', { name: 'Systems analyst assessment' })).toBeTruthy();
  expect(screen.getByText('Scope needs an operator decision')).toBeTruthy();
  expect(screen.getByText('80')).toBeTruthy();
  expect(screen.getByText('High')).toBeTruthy();
  expect(screen.getByText('Needs research')).toBeTruthy();
  expect(screen.getByText('No retained reproduction evidence')).toBeTruthy();
  expect(screen.getByText('scoped-project-issues')).toBeTruthy();
  expect(screen.getByText('only-this-project')).toBeTruthy();
  expect(screen.getByText('Coverage unknown')).toBeTruthy();
  for (const value of [
    'hidden-context',
    'hidden-reasoning',
    'hidden-candidate-payload',
    'hidden-token',
  ])
    expect(screen.queryByText(value)).toBeNull();
});

it.each([
  ['v3', 'complete', 'Complete search'],
  ['v3', 'unknown', 'Coverage unknown'],
  ['v4', 'not_checked', 'No duplicate search.'],
])(
  'shows %s duplicate coverage %s separately from capture',
  (version, duplicateCoverage, label) => {
    const eligibility = triageCompletion('eligibility');
    eligibility.output_schema.version = version;
    eligibility.public_result = {
      ...(eligibility.public_result as object),
      duplicate_coverage: duplicateCoverage,
    };
    render(<DiagnosticRecordDetails item={{ kind: 'node_completion', record: eligibility }} />);
    expect(screen.getByText(label)).toBeTruthy();
    expect(screen.getByText('Complete')).toBeTruthy();
  },
);

it.each(['pending', 'claimed', 'delivered', 'failed'] as const)(
  'keeps a %s Reporter receipt separate from the accepted decision',
  (state) => {
    render(
      <>
        <DiagnosticRecordDetails
          item={{ kind: 'node_completion', record: triageCompletion('classification') }}
        />
        <DiagnosticRecordDetails
          item={{
            kind: 'effect_delivery',
            record: {
              id: 'a'.repeat(64),
              record_id: 'b'.repeat(64),
              kind: 'work.status.projection',
              input_digest: 'c'.repeat(64),
              state,
              failure: state === 'failed' ? 'forbidden' : null,
              attempt: 2,
              available_at: 40,
              recorded_at: 42,
            },
          }}
        />
      </>,
    );
    expect(screen.getByRole('heading', { name: 'Systems analyst assessment' })).toBeTruthy();
    expect(screen.getByRole('heading', { name: 'Reporter delivery' })).toBeTruthy();
    expect(
      screen.getByText(
        {
          pending: 'Queued; delivery not confirmed',
          claimed: 'In progress; delivery not confirmed',
          delivered: 'Delivery confirmed',
          failed: 'Delivery failed',
        }[state],
      ),
    ).toBeTruthy();
    if (state === 'failed')
      expect(
        screen.getByText('Write authority unavailable; review the connection grant'),
      ).toBeTruthy();
    expect(screen.queryByRole('button', { name: /retry/i })).toBeNull();
  },
);

it('links consumed MCP observations to the original Build and retains exact dependency Run identities', () => {
  const eligibility = triageCompletion('eligibility');
  const classification = triageCompletion('classification');
  eligibility.public_result = {
    accepted: true,
    decision: 'eligible',
    reason: 'Reviewed project fit',
    evidence: [],
    lookup: {
      coverage: 'unknown',
      status: 'observed',
      capture_status: 'complete',
      observations: [],
      producer: { build_id: 'lookup-build', attempt_id: 'lookup-attempt', job_id: 'lookup-job' },
      trace_artifact_id: 'lookup-trace',
      provenance_artifact_id: 'lookup-provenance',
    },
  };
  classification.public_result = {
    accepted: true,
    admission_priority: 25,
    admission_risk: 'low',
    assessment: {
      priority_assessment: 80,
      work_kind: 'defect',
      reproducibility: 'reproduced',
      dependencies: [
        {
          run_id: 'dependency-run',
          work_id: 'dependency-work',
          work_digest: 'd'.repeat(64),
          terminal: 'completed',
        },
      ],
    },
    evidence: {
      observed: {
        status: 'completed',
        finding: 'matched',
        owner_input_digest: 'e'.repeat(64),
        record_digest: 'f'.repeat(64),
        fresh_until: 2000,
        policy: {
          tool: { identity: 'reproducer', version: 'v1', digest: 'a'.repeat(64) },
          environment: {
            identity: 'reviewed-test-environment',
            version: 'v1',
            digest: 'a'.repeat(64),
          },
          criterion: {
            identity: 'original-reproduction-criterion',
            version: 'v1',
            digest: 'b'.repeat(64),
          },
        },
        scope: {
          input_digest: 'b'.repeat(64),
          subject: {
            project_id: 'original-project',
            repository_id: 'original-repository',
            base_revision: 'original-revision',
          },
          command: { identity: 'reproducer', version: 'v1', digest: 'a'.repeat(64) },
          output: 'reproduction-report',
        },
        producer: {
          build_id: 'reproduction-build',
          attempt_id: 'reproduction-attempt',
          job_id: 'reproduction-job',
        },
      },
    },
  };
  render(
    <MemoryRouter>
      <DiagnosticRecordDetails item={{ kind: 'node_completion', record: eligibility }} />
      <DiagnosticRecordDetails item={{ kind: 'node_completion', record: classification }} />
    </MemoryRouter>,
  );
  expect(
    screen.getByRole('link', { name: 'Open retained lookup evidence' }).getAttribute('href'),
  ).toBe('/builds/lookup-build');
  expect(screen.getByRole('link', { name: 'dependency-run' }).getAttribute('href')).toBe(
    '/factory/dependency-run',
  );
  expect(screen.getByText('dependency-work')).toBeTruthy();
  expect(screen.getByText('reviewed-test-environment')).toBeTruthy();
  expect(screen.getByText('original-reproduction-criterion')).toBeTruthy();
  expect(screen.getByText('original-revision')).toBeTruthy();
  expect(screen.getByRole('link', { name: 'Open ordinary Build' }).getAttribute('href')).toBe(
    '/builds/reproduction-build',
  );
});

it.each([
  ['missing', 'Lookup scope unavailable'],
  ['cancelled', 'Search coverage unconfirmed.'],
] as const)(
  'distinguishes %s lookup coverage from observed complete capture',
  (capture, expected) => {
    const record = triageCompletion('eligibility');
    record.public_result = {
      accepted: false,
      decision: 'review',
      reason: 'No completeness proof',
      evidence: [],
      ...(capture === 'missing'
        ? {}
        : {
            lookup: {
              status: 'needs_review',
              capture_status: capture,
              coverage: 'unknown',
              observations: [],
            },
          }),
    };
    render(<DiagnosticRecordDetails item={{ kind: 'node_completion', record }} />);
    expect(screen.getByText(expected)).toBeTruthy();
    expect(screen.queryByRole('heading', { name: 'Systems analyst assessment' })).toBeNull();
  },
);

it('preserves a free-form retained reason even when it equals a finite-choice key', () => {
  const record = triageCompletion('eligibility');
  record.public_result = { accepted: false, decision: 'review', reason: 'critical', evidence: [] };
  render(<DiagnosticRecordDetails item={{ kind: 'node_completion', record }} />);
  expect(screen.getByText('critical')).toBeTruthy();
  expect(screen.queryByText('Critical')).toBeNull();
});

it('includes a retained pre-Build refusal in step diagnostics without private error text', () => {
  render(
    <DiagnosticRecordDetails
      item={{
        kind: 'node_stop',
        record: {
          id: 'stop',
          node_attempt_id: 'implementation-attempt',
          reason: { kind: 'execution_failed' },
          usage: {
            attempts: 0,
            tokens: 0,
            cost_micro_units: 0,
            elapsed_millis: 0,
            output_bytes: 0,
          },
          execution: null,
          observed_at: 1000,
          preparation_failure: 'permissions_mismatch',
        },
      }}
    />,
  );
  expect(screen.getByText('preparation failure')).toBeTruthy();
  expect(screen.getByText('permissions_mismatch')).toBeTruthy();
});

it('shows the exact retained output conflict in the stop journal', () => {
  render(
    <DiagnosticRecordDetails
      item={{
        kind: 'node_stop',
        record: {
          id: 'stop',
          node_attempt_id: 'implementation-attempt',
          reason: { kind: 'execution_failed' },
          observed_at: 1000,
          execution: null,
          usage: {
            attempts: 0,
            tokens: 0,
            cost_micro_units: 0,
            elapsed_millis: 0,
            output_bytes: 0,
          },
          build_limit_conflict: {
            configuration: {
              id: 'coder-build',
              project_id: 'project',
              version: 1,
              definition_digest: 'a'.repeat(64),
            },
            name: 'Delivery Coder',
            resource: 'artifact_count',
            required: 5,
            available: 4,
          },
        },
      }}
    />,
  );
  expect(screen.getByText('build limit conflict')).toBeTruthy();
  expect(screen.getByText('Delivery Coder')).toBeTruthy();
  expect(screen.getByText('coder-build')).toBeTruthy();
});
