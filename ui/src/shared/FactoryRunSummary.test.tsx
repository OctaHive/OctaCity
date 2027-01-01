// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, expect, it } from 'vitest';
import { runFixture } from '../../tests/fixtures/factory';
import { issueFixture } from '../../tests/fixtures/issues';
import { FactoryRunSummary } from './FactoryRunSummary';
import { createManagementApiClient } from '../api/client';

afterEach(cleanup);

it('leads with the baseline check failure and shows the exact evidence in the Run summary', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'completed' as const,
    diagnostics: {
      ...original.diagnostics,
      completion: {
        terminal: 'implementation_checks_unavailable',
        node_attempt_id: 'gate-attempt',
        node: 'implementation_result_gate',
        outcome: 'blocked',
        kind: 'failure' as const,
        command_status: null,
        public_check_failures: [
          {
            command: 'python3 -m unittest tools.tests.test_factory_model_session',
            exit_code: 1,
            blocker_reason: 'baseline_failure' as const,
            diagnostic: 'The login fixture failed on both revisions in the same environment.',
          },
        ],
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(alert.querySelector('strong')?.textContent).toBe(
    'A check failed on the original revision',
  );
  expect(
    within(alert).getByText('python3 -m unittest tools.tests.test_factory_model_session'),
  ).toBeTruthy();
  expect(within(alert).getByText('Exit code: 1')).toBeTruthy();
  expect(
    within(alert).getByText('The login fixture failed on both revisions in the same environment.'),
  ).toBeTruthy();
});

it.each([
  ['baseline_failure', 'The same check failed on the original revision.', 1],
  ['environment_failure', 'The execution environment could not complete this check.', 127],
] as const)(
  'shows a retained %s without relying on report prose',
  (blocker_reason, message, exit_code) => {
    const original = runFixture();
    const run = {
      ...original,
      state: 'completed' as const,
      diagnostics: {
        ...original.diagnostics,
        completion: {
          terminal: 'implementation_checks_unavailable',
          node_attempt_id: 'gate-attempt',
          node: 'implementation_result_gate',
          outcome: 'blocked',
          kind: 'failure' as const,
          command_status: 'environment_unavailable' as const,
          public_check_failures: [{ command: 'project test', exit_code, blocker_reason }],
        },
      },
    };
    render(
      <RouterProvider
        router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
      />,
    );
    expect(screen.getByText(message)).toBeTruthy();
    expect(screen.getByText(`Exit code: ${exit_code}`)).toBeTruthy();
  },
);

it.each([
  ['codex_output_invalid', 'Octa could not read the Codex event stream.'],
  ['codex_output_missing_terminal', 'Codex closed its event stream before reporting the result.'],
  ['codex_output_malformed_json', 'Codex emitted a malformed JSON event.'],
  ['codex_output_frame_too_large', 'A Codex event exceeded the frame size limit.'],
  ['codex_output_invalid_envelope', 'A Codex event had an invalid structure.'],
  ['codex_output_duplicate_terminal', 'Codex reported the end of the stream twice.'],
  ['codex_output_after_terminal', 'Codex emitted an event after reporting the result.'],
  ['codex_output_too_many_events', 'The Codex event stream exceeded the event count limit.'],
] as const)('shows retained %s directly in the Run summary', (runner_failure, message) => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      execution_failure: {
        node_attempt_id: 'attempt',
        node: 'protected_tests',
        build_id: 'build',
        rejection: null,
        runner_failure,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  expect(screen.getByRole('alert').textContent).toContain(message);
});

it('shows a permanent Flow preparation failure as blocked without requiring a Build or attempt', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      active_node_count: 0,
      current_nodes: [],
      flow_failure: {
        flow_run_id: 'flow-instance',
        cycle_id: 'cycle-instance',
        node: 'implementation',
        phase: 'context_preparation' as const,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(within(alert).getByText('Execution blocked')).toBeTruthy();
  expect(alert.textContent).toContain('implementation');
  expect(alert.textContent).toContain(
    'The configured context could not be prepared for the selected code resource. Review the context and source revision bindings.',
  );
  expect(
    within(alert).getByRole('link', { name: 'Open Flow diagnostics' }).getAttribute('href'),
  ).toContain('diagnostic_id=flow-instance');
  expect(screen.queryByText(/Open Build/)).toBeNull();
});

it('identifies an invalid Context input without requiring a Build or exposing private error text', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      flow_failure: {
        flow_run_id: 'child-flow',
        cycle_id: 'child-cycle',
        node: 'implementation',
        phase: 'context_preparation' as const,
        reason: { kind: 'context_input_invalid' as const, input: 'candidate_manifest' },
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(alert.textContent).toContain(
    'The required context input "candidate_manifest" failed validation.',
  );
  expect(
    within(alert).getByRole('link', { name: 'Open Flow diagnostics' }).getAttribute('href'),
  ).toContain('diagnostic_id=child-flow');
  expect(screen.queryByText(/Open Build/)).toBeNull();
});

it('explains that the configured profile-selection deadline expired', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      flow_failure: {
        flow_run_id: 'profile-flow',
        cycle_id: 'profile-cycle',
        node: 'implementation',
        phase: 'node_execution' as const,
        reason: { kind: 'profile_selection_timed_out' as const },
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(alert.textContent).toContain('The configured profile-selection deadline expired.');
  expect(alert.textContent).toContain(
    'Cancel this Run, then start a new one and select a profile within the configured time.',
  );
});

it('shows which step exceeded its configured deadline before creating a Build', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      flow_failure: {
        flow_run_id: 'delivery-flow',
        cycle_id: 'delivery-cycle',
        node: 'baseline_result',
        phase: 'node_execution' as const,
        reason: { kind: 'node_execution_timed_out' as const, limit_millis: 1000 },
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(alert.textContent).toContain('baseline_result');
  expect(alert.textContent).toContain(
    'The step ran out of time. Its configured limit was 1,000 ms.',
  );
  expect(screen.queryByText(/Open Build/)).toBeNull();
});

it('shows an access conflict as blocked with the pinned policy and a configuration repair link', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      execution_failure: {
        node_attempt_id: 'attempt',
        node: 'protected_tests',
        build_id: null,
        rejection: null,
        access_conflict: {
          name: 'Delivery',
          profile: {
            project_id: original.project_id,
            id: 'access-id',
            version: 3,
            digest: 'a'.repeat(64),
          },
          category: 'plugins' as const,
          required: { identity: 'codex', version: '0.10.0', digest: 'b'.repeat(64) },
        },
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(within(alert).getByText('Execution blocked')).toBeTruthy();
  expect(alert.textContent).toContain('Delivery · v3');
  expect(alert.textContent).toContain('codex · 0.10.0');
  expect(alert.textContent).toContain('protected_tests');
  const target = new URL(
    within(alert)
      .getByRole('link', { name: 'Review configuration access profile' })
      .getAttribute('href')!,
    'https://console.test',
  );
  expect(target.searchParams.get('focus_field')).toBe('/permission_ceiling');
  expect(target.searchParams.get('edit_configuration')).toBe(original.configuration_id);
});

it.each(['check_execution_failed', 'check_timed_out', 'check_dependency_unavailable'] as const)(
  'connects %s to the actual execution and its historical access constraint',
  (reason) => {
    const original = runFixture();
    const run = {
      ...original,
      state: 'completed' as const,
      diagnostics: {
        ...original.diagnostics,
        completion: {
          terminal: 'blocked',
          node_attempt_id: 'gate-attempt',
          node: 'baseline_result',
          outcome: 'blocked',
          kind: 'failure' as const,
          command_status: 'environment_unavailable' as const,
          preparation_failure: reason,
          public_check_failures: [
            {
              command: 'project-check --verify',
              exit_code: -1,
              diagnostic: 'Tool reported EIO while opening its input',
            },
          ],
        },
        failure_context: {
          node_attempt_id: 'verification-attempt',
          node: 'tests_on_base',
          build_id: 'verification-build',
          definition: { id: 'flow-id', version: 2, digest: 'c'.repeat(64) },
          node_index: 4,
          limits: [
            {
              resource: 'process_count' as const,
              requested: 256,
              effective: 64,
              sources: [
                {
                  kind: 'access_profile' as const,
                  name: 'Delivery',
                  reference: {
                    project_id: original.project_id,
                    id: 'access-id',
                    version: 1,
                    digest: 'a'.repeat(64),
                  },
                },
              ],
            },
          ],
        },
      },
    };
    render(
      <RouterProvider
        router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
      />,
    );
    const alert = screen.getByRole('alert');
    expect(within(alert).getByText('Failed step: tests_on_base')).toBeTruthy();
    const limits = within(alert).getByRole('table', { name: 'Execution resource limits' });
    expect(limits.textContent).toContain('256');
    expect(limits.textContent).toContain('64');
    expect(limits.textContent).toContain('Delivery · v1');
    expect(
      within(alert).getByRole('link', { name: 'Open execution Build' }).getAttribute('href'),
    ).toBe('/builds/verification-build');
    const fix = within(alert).getByRole('link', { name: 'Review configuration access profile' });
    const target = new URL(fix.getAttribute('href')!, 'https://console.test');
    expect(target.searchParams.get('configuration_id')).toBe(original.configuration_id);
    expect(target.searchParams.get('focus_field')).toBe('/permission_ceiling');
    expect(target.searchParams.get('edit_configuration')).toBe(original.configuration_id);
    const journal = new URL(
      within(alert).getByRole('link', { name: 'Open step diagnostics' }).getAttribute('href')!,
      'https://console.test',
    );
    expect(journal.searchParams.get('diagnostic')).toBe('node-completions');
    expect(journal.searchParams.get('node_attempt_id')).toBe('gate-attempt');
  },
);

it('explains a credential check refusal without presenting it as a pending task', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      execution_failure: {
        node_attempt_id: 'credential-attempt',
        node: 'author',
        build_id: 'failed-build',
        rejection: null,
        execution_not_started: true,
        credential_check_failed: true,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(within(alert).getByText(/credential access check failed/i)).toBeTruthy();
  expect(alert.textContent).toMatch(/sign in/i);
  expect(alert.textContent).not.toMatch(/waiting/i);
});

it('explains unavailable accounting after a failed execution without describing it as cancellation', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      budget: { ...original.diagnostics.budget, usage_incomplete: true },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const notices = screen
    .getAllByRole('alert')
    .map((item) => item.textContent)
    .join(' ');
  expect(notices).toMatch(/execution.*stopped.*usage.*unavailable/i);
  expect(notices).not.toMatch(/cancelled/i);
});

it('explains a stopped execution instead of presenting it as a pending wait', () => {
  const run = { ...runFixture(), state: 'stopped' as const };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  expect(screen.getByRole('status').textContent).toContain('a step failed');
  expect(screen.getByRole('status').textContent).toContain('retry');
});

it.each([0, 7])(
  'shows unpriced usage without presenting its known subtotal %s as total cost',
  (known) => {
    const resource = runFixture();
    resource.diagnostics.budget.usage.cost_micro_units = {
      status: 'unknown',
      known_micro_units: known,
    };
    render(
      <RouterProvider
        router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={resource} /> }])}
      />,
    );
    const metric = screen.getByText('Cost, micro-units').closest('div')!;
    expect(within(metric).getByText('Unknown')).toBeTruthy();
    expect(metric.textContent).not.toContain('0 /');
    if (known > 0) expect(within(metric).getByText(/Known subtotal: 7/)).toBeTruthy();
    else expect(within(metric).queryByText(/Known subtotal/)).toBeNull();
  },
);
it.each([null, 'reviewed-request'])(
  'links an authorized original Run to its exact task lineage (%s)',
  (request) => {
    const run = runFixture();
    const issue = issueFixture(run.project_id);
    const association = {
      project_id: run.project_id,
      issue_id: issue.id,
      work_id: run.work_id,
      run_id: run.id,
      request_id: request,
      requirements_version: request ? 7 : null,
    };
    const resource = { ...run, issue_association: association };
    const router = createMemoryRouter([
      { path: '/', element: <FactoryRunSummary run={resource} /> },
    ]);
    render(<RouterProvider router={router} />);
    const link = screen.getByRole('link', { name: 'Open task' });
    const url = new URL(link.getAttribute('href')!, 'https://console.example');
    expect(url.pathname).toBe(`/projects/${run.project_id}/issues/${issue.id}`);
    expect(url.searchParams.get('section')).toBe('runs');
    expect(url.searchParams.get(request ? 'execution' : 'work')).toBe(request ?? run.work_id);
    expect(url.searchParams.has(request ? 'work' : 'execution')).toBe(false);
  },
);

it('treats an unavailable task link as incomplete coverage without claiming the Run has no task', () => {
  const resource = { ...runFixture(), issue_association: null };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={resource} /> }])}
    />,
  );
  expect(screen.getByText('Task link unavailable or association pending.')).toBeTruthy();
  expect(screen.queryByRole('link', { name: 'Open task' })).toBeNull();
});
it('shows a blocked terminal and its environment cause instead of presenting completion as success', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'completed' as const,
    diagnostics: {
      ...original.diagnostics,
      completion: {
        terminal: 'baseline-blocked',
        node_attempt_id: 'baseline-attempt',
        node: 'baseline_result',
        outcome: 'blocked',
        kind: 'failure' as const,
        command_status: 'environment_unavailable' as const,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(within(alert).getByText('Run outcome: blocked')).toBeTruthy();
  expect(within(alert).getByText(/verification environment is unavailable/i)).toBeTruthy();
  expect(
    within(alert).getByRole('link', { name: 'Open step diagnostics' }).getAttribute('href'),
  ).toContain('node_attempt_id=baseline-attempt');
  expect(screen.queryByText('completed')).toBeNull();
});

it.each([
  ['workspace_exhausted', /verification workspace ran out of disk space.*workspace disk limit/i],
  ['dependency_mismatch', /dependencies differ.*update the verification environment/i],
  [
    'generated_contract_mismatch',
    /API contracts or generators differ.*update the verification environment/i,
  ],
  ['toolchain_unavailable', /installed verification tools are missing or damaged/i],
  ['octa_source_unavailable', /Octa source from Cargo.lock is missing in the image/i],
  ['api_export_failed', /offline OpenAPI export failed/i],
  [
    'source_preparation_rejected',
    /offline OpenAPI preparation rejected the checked source.*checks did not start/i,
  ],
  ['preparation_timed_out', /preparing the verification environment exceeded its time limit/i],
  ['check_execution_failed', /verification could not produce a trustworthy test result/i],
  ['check_timed_out', /running the verification exceeded its time limit/i],
  ['check_output_limit_exceeded', /verification output exceeded its size limit/i],
  ['check_dependency_unavailable', /verification reported a missing or unavailable module/i],
  [
    'repository_check_plan_mismatch',
    /installed verifier does not match the repository check plan/i,
  ],
  ['check_browser_unavailable', /verification reported a missing browser executable/i],
  [
    'assertion_result_missing',
    /verification exited without a confirmed assertion result or usable failure data/i,
  ],
] as const)('explains the safe preparation failure %s', (reason, explanation) => {
  const original = runFixture();
  const run: ReturnType<typeof runFixture> = {
    ...original,
    state: 'completed',
    diagnostics: {
      ...original.diagnostics,
      completion: {
        terminal: 'baseline-blocked',
        node_attempt_id: 'baseline-attempt',
        node: 'baseline_result',
        outcome: 'blocked',
        kind: 'failure',
        command_status:
          reason === 'source_preparation_rejected' ? 'needs_input' : 'environment_unavailable',
        preparation_failure: reason,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  expect(within(screen.getByRole('alert')).getByText(explanation)).toBeTruthy();
});

it('explains a candidate gate preparation failure without an observation status', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'completed' as const,
    diagnostics: {
      ...original.diagnostics,
      completion: {
        terminal: 'validation_failed',
        node_attempt_id: 'candidate-gate-attempt',
        node: 'protected_validation_gate',
        outcome: 'failed',
        kind: 'failure' as const,
        command_status: null,
        preparation_failure: 'dependency_mismatch' as const,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(within(alert).getByText('Run outcome: failed')).toBeTruthy();
  expect(
    within(alert).getByText(/dependencies differ.*update the verification environment/i),
  ).toBeTruthy();
  expect(
    within(alert).getByRole('link', { name: 'Open step diagnostics' }).getAttribute('href'),
  ).toContain('node_attempt_id=candidate-gate-attempt');
});

it('shows the persisted missing execution and the exact step from the Run details HTTP response', async () => {
  const fixture = runFixture();
  const retained = {
    ...fixture,
    state: 'waiting',
    diagnostics: {
      ...fixture.diagnostics,
      execution_unavailable: {
        id: 'retained-attempt',
        flow_run_id: 'retained-flow',
        cycle_id: 'retained-cycle',
        node: 'implementation',
        attempt: 1,
      },
    },
  };
  const api = createManagementApiClient(
    async () =>
      new Response(JSON.stringify(retained), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
  );
  const { data: run } = await api.GET('/api/v1/factory-runs/{factory_run_id}', {
    params: { path: { factory_run_id: fixture.id } },
  });
  if (!run) throw new Error('Run details must be returned');
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(alert.textContent).toContain(
    'The execution environment saved for this Run is unavailable.',
  );
  expect(alert.textContent).toContain('implementation');
  expect(
    within(alert).getByRole('link', { name: 'Open step diagnostics' }).getAttribute('href'),
  ).toContain('node_attempt_id=retained-attempt');
  expect(screen.queryByText('Run outcome: completed')).toBeNull();
});

it('explains an environment startup failure without claiming that the agent executed the task', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      execution_failure: {
        node_attempt_id: 'startup-attempt',
        node: 'protected_tests',
        build_id: 'failed-build',
        rejection: null,
        execution_not_started: true,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(within(alert).getByText(/execution environment could not start/i)).toBeTruthy();
  expect(within(alert).getByText(/task was not started/i)).toBeTruthy();
  expect(within(alert).queryByText(/metadata was not retained/i)).toBeNull();
});

it('shows a confirmed execution timeout even when terminal consumption is unknown', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      budget: { ...original.diagnostics.budget, usage_incomplete: true },
      execution_failure: {
        node_attempt_id: 'timed-out-attempt',
        node: 'protected_tests',
        build_id: 'failed-build',
        rejection: null,
        execution_timed_out: true,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert', { name: 'Why execution stopped' });
  expect(within(alert).getByText(/execution exceeded its time limit/i)).toBeTruthy();
  expect(within(alert).queryByText(/metadata was not retained/i)).toBeNull();
  expect(
    within(alert).getByRole('link', { name: 'Open failed step' }).getAttribute('href'),
  ).toContain('node_attempt_id=timed-out-attempt');
  expect(screen.getByText(/aggregate usage is unavailable/i)).toBeTruthy();
});

it('names the missing and duplicated required repository checks in the Run summary', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      execution_failure: {
        node_attempt_id: 'validation-attempt',
        node: 'protected_validation',
        build_id: 'verification-build',
        rejection: {
          kind: 'repository_checks' as const,
          missing: ['repository.unit'],
          duplicated: ['repository.lint'],
          unexpected: 1,
        },
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert', { name: 'Why execution stopped' });
  expect(alert.textContent).toContain('Missing required repository checks: repository.unit');
  expect(alert.textContent).toContain('Duplicate required repository checks: repository.lint');
  expect(alert.textContent).toContain('Unexpected repository check results: 1');
});

it('explains why a retained verifier with incomplete target results stopped the Run', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      execution_failure: {
        node_attempt_id: 'validation-attempt',
        node: 'protected_validation',
        build_id: 'verification-build',
        rejection: { kind: 'repository_check_targets' as const },
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert', { name: 'Why execution stopped' });
  expect(within(alert).getByText(/results for every required repository target/i)).toBeTruthy();
  expect(
    within(alert).getByRole('link', { name: 'Open failed step' }).getAttribute('href'),
  ).toContain('node_attempt_id=validation-attempt');
});

it('keeps cancelled accounting explicitly incomplete instead of claiming zero consumption', () => {
  const run = runFixture();
  const resource = {
    ...run,
    state: 'cancelled' as const,
    diagnostics: {
      ...run.diagnostics,
      budget: { ...run.diagnostics.budget, usage_incomplete: true },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={resource} /> }])}
    />,
  );
  expect(screen.getByRole('alert').textContent).toMatch(/cancelled.*usage.*unavailable/i);
  const tokens = screen.getByText('Tokens').closest('div')!;
  expect(within(tokens).getByText('Unknown')).toBeTruthy();
  expect(tokens.textContent).not.toMatch(/0 \/ /);
});

it('shows a rejected frozen input as blocked with the exact step and a repair action, without an invented attempt', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      execution_failure: null,
      input_rejection: {
        flow_run_id: 'blocked-flow',
        cycle_id: 'blocked-cycle',
        node: 'baseline_result',
        schema: { identity: 'command-observation', version: 'v1', digest: 'a'.repeat(64) },
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(within(alert).getByText('Execution blocked')).toBeTruthy();
  expect(alert.textContent).toContain('baseline_result');
  expect(alert.textContent).toContain('Input schema: command-observation · v1');
  expect(alert.textContent).toMatch(/input.*schema/i);
  expect(alert.textContent).toMatch(/cancel this run/i);
  expect(alert.textContent).toMatch(/update.*dependencies.*publish.*new run/i);
  expect(within(alert).queryByRole('link')).toBeNull();
  expect(alert.textContent).not.toMatch(/retry|unknown|completed/i);
  expect(screen.getByText(/blocked · v/)).toBeTruthy();
});

it('shows both retained blockers during cancellation and clears only the recovered reason', async () => {
  const fixture = runFixture();
  const missing = {
    ...fixture,
    state: 'stopped',
    diagnostics: {
      ...fixture.diagnostics,
      input_rejection: {
        flow_run_id: 'flow',
        cycle_id: 'cycle',
        node: 'verifier',
        schema: { identity: 'report', version: 'v1', digest: 'a'.repeat(64) },
      },
      execution_unavailable: {
        id: 'tester-attempt',
        flow_run_id: 'flow',
        cycle_id: 'cycle',
        node: 'tester',
        attempt: 1,
      },
    },
  };
  const states = [
    missing,
    { ...missing, diagnostics: { ...missing.diagnostics, execution_unavailable: null } },
    {
      ...missing,
      state: 'cancelled',
      diagnostics: { ...missing.diagnostics, input_rejection: null, execution_unavailable: null },
    },
  ];
  let read = 0;
  const api = createManagementApiClient(
    async () =>
      new Response(JSON.stringify(states[read++]), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
  );
  const next = async () => {
    const { data: run } = await api.GET('/api/v1/factory-runs/{factory_run_id}', {
      params: { path: { factory_run_id: fixture.id } },
    });
    if (!run) throw new Error('Run details must be returned');
    return (
      <RouterProvider
        router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
      />
    );
  };
  const view = render(await next());
  expect(
    screen.getByText(/selected step data does not match its frozen input schema/i),
  ).toBeTruthy();
  expect(screen.getByText(/execution environment saved for this Run is unavailable/i)).toBeTruthy();
  expect(
    screen.getByRole('link', { name: 'Open step diagnostics' }).getAttribute('href'),
  ).toContain('node_attempt_id=tester-attempt');
  expect(screen.getByText(/step: tester/i)).toBeTruthy();
  expect(screen.getByText(/blocked · v/)).toBeTruthy();
  view.rerender(await next());
  expect(screen.queryByText(/execution environment saved for this Run is unavailable/i)).toBeNull();
  expect(
    screen.getByText(/selected step data does not match its frozen input schema/i),
  ).toBeTruthy();
  view.rerender(await next());
  expect(screen.queryByRole('alert')).toBeNull();
  expect(screen.getByText(/cancelled · v/)).toBeTruthy();
});

it('explains why a stopped Run holds admission capacity and how to release it', () => {
  render(
    <RouterProvider
      router={createMemoryRouter([
        { path: '/', element: <FactoryRunSummary run={{ ...runFixture(), state: 'stopped' }} /> },
      ])}
    />,
  );
  expect(screen.getByText(/still occupies.*Run slot/i).textContent).toMatch(/Request cancellation/);
});

it('keeps an old failed Run readable without inventing missing execution limits', () => {
  const original = runFixture();
  render(
    <RouterProvider
      router={createMemoryRouter([
        {
          path: '/',
          element: (
            <FactoryRunSummary
              run={{
                ...original,
                state: 'completed',
                diagnostics: {
                  ...original.diagnostics,
                  completion: {
                    terminal: 'blocked',
                    node_attempt_id: 'historical-attempt',
                    node: 'gate',
                    outcome: 'blocked',
                    kind: 'failure',
                    command_status: null,
                  },
                },
              }}
            />
          ),
        },
      ])}
    />,
  );
  expect(screen.getByText('Execution resource limits are unavailable for this Run.')).toBeTruthy();
  expect(screen.queryByText('Resource limits were not retained for this execution.')).toBeNull();
  expect(screen.queryByRole('table', { name: 'Execution resource limits' })).toBeNull();
});

it.each([
  ['search_failed', 'Search error. Coverage unconfirmed.'],
  ['issue_read_failed', 'Could not read the task.'],
  ['evidence_expired', 'Evidence expired'],
] as const)(
  'explains Triage review for %s without labelling the gate as failed',
  (reason, detail) => {
    const original = runFixture();
    const run = {
      ...original,
      state: 'completed' as const,
      diagnostics: {
        ...original.diagnostics,
        completion: {
          terminal: 'project_review',
          node_attempt_id: 'triage-attempt',
          node: 'eligibility_gate',
          outcome: 'review',
          kind: 'success' as const,
          command_status: null,
          triage_review_reason: reason,
        },
      },
    };
    render(
      <RouterProvider
        router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
      />,
    );
    expect(screen.getByText('Step · eligibility_gate')).toBeTruthy();
    expect(screen.getByText(detail)).toBeTruthy();
    expect(screen.queryByText('Failed step: eligibility_gate')).toBeNull();
  },
);

it.each([
  [
    'validation_expired',
    'The code review or protected validation expired before the pull request was published.',
  ],
  ['provider_rejected', 'The repository provider rejected the pull request.'],
  [
    'candidate_proof_mismatch',
    'The review or validation does not match the candidate submitted for publication.',
  ],
  ['invalid_review_metadata', 'The pull request title or description is invalid.'],
  ['publication_conflict', 'The repository state conflicts with the prepared pull request.'],
] as const)('shows the saved publication reason %s in the Run overview', (reason, message) => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'completed' as const,
    diagnostics: {
      ...original.diagnostics,
      completion: {
        terminal: 'publication_blocked',
        node_attempt_id: 'publication-attempt',
        node: 'publish_pull_request',
        outcome: 'rejected',
        kind: 'failure' as const,
        command_status: null,
        publication_failure: reason,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );

  expect(screen.getByText(message)).toBeTruthy();
  expect(screen.getByText('Failed step: publish_pull_request')).toBeTruthy();
});

it('shows the retained rate-limit check failure without claiming that sign-in was revoked', () => {
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      execution_failure: {
        node_attempt_id: 'credential-attempt',
        node: 'protected_tests',
        build_id: 'failed-build',
        rejection: null,
        execution_not_started: true,
        credential_check_failed: true,
        credential_check_failure: 'rate_limits' as const,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(alert.textContent).toContain(
    'Could not read account rate limits during the access check. Retry or check provider availability.',
  );
  expect(alert.textContent).not.toMatch(/sign in/i);
});

it('shows the retained image registry refusal in the Run without backend URLs or logs', () => {
  const original = runFixture();
  const pinnedImage = 'local.octacity/factory-delivery@sha256:' + 'a'.repeat(64);
  const run = {
    ...original,
    state: 'stopped' as const,
    diagnostics: {
      ...original.diagnostics,
      execution_failure: {
        node_attempt_id: 'image-startup',
        node: 'test_on_base',
        build_id: 'image-build',
        rejection: null,
        execution_not_started: true,
        environment_failure: 'image_registry' as const,
        environment_image: pinnedImage,
      },
    },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(within(alert).getByText(/image could not be obtained from the registry/i)).toBeTruthy();
  expect(within(alert).getByText(pinnedImage)).toBeTruthy();
  expect(alert.textContent).toContain('test_on_base');
  expect(alert.textContent).not.toContain('https://');
});

it.each([
  ['build_request_invalid', 'Invalid Build request. Check settings/access.'],
  ['build_configuration_invalid', 'Build/source mismatch. Update dependencies.'],
  ['permissions_mismatch', 'Insufficient permissions. Check profile/access.'],
  [
    'repository_verifier_isolation_required',
    'The pinned verifier requires isolation before it can run repository checks.',
  ],
  [
    'protected_verifier_output_mismatch',
    'The protected verifier’s report or facts do not match the output contract pinned to this Run.',
  ],
  [
    'pr_rework_verification_unavailable',
    'The original protected verification inputs are missing or have expired.',
  ],
  [
    'pr_rework_verification_mismatch',
    'The original protected verification inputs or verifier differ from the values pinned to this Run.',
  ],
  [
    'dependency_integrity_mismatch',
    'The size or digest of a dependency or retained Build input differs from its expected value.',
  ],
  [
    'dependency_download_unavailable',
    'A required dependency or retained Build input is unavailable.',
  ],
  [
    'dependency_source_denied',
    'A dependency source is outside the approved hosts, or the download redirected.',
  ],
  ['dependency_preparation_timeout', 'Dependency preparation exceeded its time limit.'],
  [
    'dependency_candidate_invalid',
    'The retained Git candidate could not be verified against its base revision.',
  ],
  [
    'dependency_invocation_mismatch',
    'The installed task differs from the task approved for this environment.',
  ],
] as const)('explains a pre-Build refusal %s without inventing a Job link', (reason, message) => {
  const run = runFixture();
  run.state = 'stopped';
  run.diagnostics.execution_failure = {
    node_attempt_id: 'implementation-attempt',
    node: 'implementation',
    build_id: null,
    rejection: null,
    preparation_failure: reason,
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = within(screen.getByRole('alert'));
  expect(alert.getByText('Execution blocked')).toBeTruthy();
  expect(alert.getByText(message)).toBeTruthy();
  expect(screen.getByText('blocked · v2')).toBeTruthy();
  expect(alert.getByRole('link', { name: 'Open failed step' }).getAttribute('href')).toContain(
    'implementation-attempt',
  );
  expect(screen.queryByRole('link', { name: 'Open execution details' })).toBeNull();
});

it.each([
  [
    'pr_rework_verification_unavailable',
    'The original protected verification inputs are missing or have expired.',
  ],
  ['validation_inputs_unavailable', 'The verifier’s input evidence could not be restored.'],
  [
    'validation_evidence_expired',
    'The verification report had expired by the time the result was observed.',
  ],
] as const)('shows %s for an already executed verifier', (kind, message) => {
  const run = runFixture();
  run.state = 'stopped';
  run.diagnostics.execution_failure = {
    node_attempt_id: 'completed-verifier',
    node: 'verified',
    build_id: 'verifier-build',
    rejection: { kind },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  expect(within(screen.getByRole('alert')).getByText(message)).toBeTruthy();
  expect(screen.getByRole('link', { name: 'Open failed step' }).getAttribute('href')).toContain(
    'completed-verifier',
  );
});

it('shows the Build timeout alongside the failure to recover verifier inputs', () => {
  const run = runFixture();
  run.state = 'stopped';
  run.diagnostics.execution_failure = {
    node_attempt_id: 'timed-out-verifier',
    node: 'verified',
    build_id: 'verifier-build',
    execution_timed_out: true,
    rejection: { kind: 'validation_inputs_unavailable' },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = within(screen.getByRole('alert'));
  expect(
    alert.getByText(
      'The execution exceeded its time limit. Review the step deadline and execution history before retrying.',
    ),
  ).toBeTruthy();
  expect(alert.getByText('The verifier’s input evidence could not be restored.')).toBeTruthy();
});

const publicationConfirmationWindowMessage = 'PR not sent. No time to confirm.';

it.each([
  ['fetch_base', 'Publication timed out while fetching the base commit.'],
  ['create_pull_request', 'Publication timed out while creating the pull request.'],
  ['update_pull_request', 'Publication timed out while updating the pull request.'],
  ['confirmation_window', publicationConfirmationWindowMessage],
] as const)('shows which publication operation timed out (%s)', (phase, message) => {
  const run = runFixture();
  run.state = 'stopped';
  run.diagnostics.execution_failure = {
    node_attempt_id: 'publication-attempt',
    node: 'publish_pull_request',
    build_id: null,
    rejection: { kind: 'publication_timed_out', phase },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = within(screen.getByRole('alert'));
  expect(alert.getByText(message)).toBeTruthy();
  expect(alert.getByRole('link', { name: 'Open failed step' }).getAttribute('href')).toContain(
    'publication-attempt',
  );
});

it.each(['create_pull_request', 'confirmation_window', undefined] as const)(
  'shows publication recovery while checking the pull request (%s)',
  (phase) => {
    const original = runFixture();
    const run = {
      ...original,
      state: 'waiting' as const,
      diagnostics: {
        ...original.diagnostics,
        publication_recovery: {
          node_attempt_id: 'publication-attempt',
          node: 'publish_pull_request',
          ...(phase ? { phase } : {}),
        },
      },
    };
    render(
      <RouterProvider
        router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
      />,
    );
    const notice = within(screen.getByRole('status'));
    if (phase === 'confirmation_window') {
      expect(notice.queryByText('Awaiting external confirmation')).toBeNull();
      expect(notice.getByText(publicationConfirmationWindowMessage)).toBeTruthy();
    } else {
      expect(notice.getByText('Awaiting external confirmation')).toBeTruthy();
    }
    expect(
      notice.queryByText('Publication timed out while creating the pull request.') !== null,
    ).toBe(phase === 'create_pull_request');
    expect(
      notice.getByRole('link', { name: 'Step · publish_pull_request' }).getAttribute('href'),
    ).toContain('node_attempt_id=publication-attempt');
    expect(screen.queryByRole('alert')).toBeNull();
  },
);

it.each([
  ['directory_unavailable', 'The private directory for publication inputs is unavailable.'],
  ['artifact_size_limit', 'The combined size of the publication inputs exceeds the allowed limit.'],
] as const)(
  'shows a local publication preparation failure (%s)',
  (preparation_failure, message) => {
    const original = runFixture();
    const run = {
      ...original,
      state: 'waiting' as const,
      diagnostics: {
        ...original.diagnostics,
        publication_recovery: {
          node_attempt_id: 'publication-attempt',
          node: 'publish_pull_request',
          preparation_failure,
        },
      },
    };
    render(
      <RouterProvider
        router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
      />,
    );
    const notice = within(screen.getByRole('status'));
    expect(notice.getByText(message)).toBeTruthy();
    expect(notice.queryByText('Awaiting external confirmation')).toBeNull();
  },
);

it('shows measured usage and the frozen budget alongside lost verifier inputs', () => {
  const run = runFixture();
  run.state = 'stopped';
  run.diagnostics.execution_failure = {
    node_attempt_id: 'stopped-verifier',
    node: 'verified',
    build_id: 'verifier-build',
    budget_exceeded: { resource: 'elapsed_time', actual: 1205, limit: 1000 },
    rejection: { kind: 'pr_rework_verification_unavailable' },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = within(screen.getByRole('alert'));
  expect(
    alert.getByText(/Budget exceeded: Elapsed, ms\. Recorded: 1205; limit: 1000\./),
  ).toBeTruthy();
  expect(
    alert.getByText('The original protected verification inputs are missing or have expired.'),
  ).toBeTruthy();
});

it('restores the pre-Build timeout from Run details after reloading the view', async () => {
  const fixture = runFixture();
  const retained = {
    ...fixture,
    state: 'stopped',
    diagnostics: {
      ...fixture.diagnostics,
      execution_failure: {
        node_attempt_id: 'expired-implementation',
        node: 'implementation',
        build_id: null,
        rejection: null,
        preparation_failure: 'dispatch_deadline_exceeded',
      },
    },
  };
  let reads = 0;
  const api = createManagementApiClient(async () => {
    reads++;
    return new Response(JSON.stringify(retained), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    });
  });
  const view = async () => {
    const { data: run } = await api.GET('/api/v1/factory-runs/{factory_run_id}', {
      params: { path: { factory_run_id: fixture.id } },
    });
    if (!run) throw new Error('Run details must be returned');
    return (
      <RouterProvider
        router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
      />
    );
  };
  const assertTimeout = () => {
    const alert = within(screen.getByRole('alert'));
    expect(alert.getByText('Execution blocked')).toBeTruthy();
    expect(alert.getByText('Step deadline expired before Build creation.')).toBeTruthy();
    expect(screen.getByText('blocked · v2')).toBeTruthy();
    expect(alert.getByRole('link', { name: 'Open failed step' }).getAttribute('href')).toContain(
      'expired-implementation',
    );
    expect(screen.queryByRole('link', { name: 'Open execution details' })).toBeNull();
  };
  const first = render(await view());
  assertTimeout();
  first.unmount();
  render(await view());
  assertTimeout();
  expect(reads).toBe(2);
});

it('shows a retained Build output conflict with required and available limits and a repair action', async () => {
  const fixture = runFixture();
  const raw = {
    ...fixture,
    state: 'stopped',
    diagnostics: {
      ...fixture.diagnostics,
      execution_failure: {
        node: 'implementation',
        node_attempt_id: 'implementation-attempt',
        build_id: null,
        rejection: null,
        preparation_failure: 'build_configuration_invalid',
      },
      failure_context: {
        node: 'implementation',
        node_attempt_id: 'implementation-attempt',
        build_id: null,
        definition: { id: 'flow', version: 3, digest: 'b'.repeat(64) },
        node_index: 2,
        limits: [
          {
            resource: 'artifact_count',
            requested: 5,
            effective: 4,
            sources: [
              {
                kind: 'build_configuration',
                name: 'Delivery Coder',
                reference: {
                  id: 'ordinary-coder-build',
                  version: 1,
                  project_id: fixture.project_id,
                  definition_digest: 'a'.repeat(64),
                },
              },
            ],
          },
        ],
      },
    },
  };
  const api = createManagementApiClient(
    async () =>
      new Response(JSON.stringify(raw), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
  );
  const { data: run } = await api.GET('/api/v1/factory-runs/{factory_run_id}', {
    params: { path: { factory_run_id: fixture.id } },
  });
  if (!run) throw new Error('Run details are required');
  const view = () => (
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />
  );
  const assertConflict = () => {
    const alert = within(screen.getByRole('alert'));
    expect(alert.getByText('Build Configuration limits cannot satisfy this step.')).toBeTruthy();
    expect(alert.getByRole('columnheader', { name: 'Limit' })).toBeTruthy();
    const row = within(alert.getByRole('row', { name: /Artifact count/ }));
    expect(row.getByRole('cell', { name: '5' })).toBeTruthy();
    expect(row.getByRole('cell', { name: 'Available: 4' })).toBeTruthy();
    expect(row.getByText(/Delivery Coder.*v1/)).toBeTruthy();
    expect(row.getByText('ordinary-coder-build')).toBeTruthy();
    expect(
      row.getByText(
        'Publish a Build Configuration with a limit of at least 5, or select a compatible executor.',
      ),
    ).toBeTruthy();
    const target = new URL(
      row.getByRole('link', { name: 'Review step executor' }).getAttribute('href')!,
      'http://console',
    );
    expect(target.searchParams.get('edit_flow')).toBe('flow');
    expect(target.searchParams.get('focus_field')).toBe('/root/nodes/2/build');
    expect(alert.queryByText('Build/source mismatch. Update dependencies.')).toBeNull();
    expect(alert.queryByRole('link', { name: 'Open execution Build' })).toBeNull();
  };
  const first = render(view());
  assertConflict();
  first.unmount();
  render(view());
  assertConflict();
});

it.each([false, true])(
  'separates recorded Run consumption from frozen step limits (incomplete: %s)',
  (incomplete) => {
    const run = { ...runFixture(), state: 'stopped' as const };
    run.diagnostics.failure_context = {
      node: 'implementation',
      node_attempt_id: 'attempt',
      node_index: 0,
      definition: { id: 'flow', version: 1, digest: 'a'.repeat(64) },
      build_id: 'build',
      limits: [{ resource: 'elapsed_millis', requested: 900000, effective: 900000, sources: [] }],
    };
    run.diagnostics.budget.usage_incomplete = incomplete;
    run.diagnostics.budget.limit.max_elapsed_millis = 3600000;
    run.diagnostics.budget.usage.elapsed_millis = 12345;
    run.diagnostics.budget.usage.tokens = 0;
    render(
      <RouterProvider
        router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
      />,
    );
    const limits = screen.getByRole('table', { name: 'Execution resource limits' });
    expect(limits.textContent).toContain('900000');
    expect(limits.textContent).not.toContain('12345');
    const consumption = screen.getByRole('region', { name: 'Actual Run consumption' });
    expect(consumption.closest('[role="alert"]')).toBeNull();
    expect(consumption.textContent).not.toContain('900000');
    const elapsed = within(within(consumption).getByText('Elapsed, ms').closest('div')!);
    const tokens = within(within(consumption).getByText('Tokens').closest('div')!);
    if (incomplete) {
      expect(elapsed.getByText('Unknown')).toBeTruthy();
      expect(elapsed.getByText(/Known subtotal: 12345/)).toBeTruthy();
      expect(tokens.getByText('Unknown')).toBeTruthy();
      expect(tokens.queryByText('0')).toBeNull();
    } else {
      expect(elapsed.getByText('12345', { exact: false })).toBeTruthy();
      expect(tokens.getByText('0')).toBeTruthy();
    }
    expect(within(consumption).getByText(/whole Run/)).toBeTruthy();
  },
);

it('shows verified step token consumption and the frozen execution limit from Run details', async () => {
  const original = runFixture();
  const retained = {
    ...original,
    state: 'stopped',
    diagnostics: {
      ...original.diagnostics,
      execution_failure: {
        node_attempt_id: 'coder-attempt',
        node: 'implementation',
        build_id: 'coder-build',
        rejection: null,
        budget_exceeded: { resource: 'tokens', actual: 3200093, limit: 3000000 },
      },
    },
  };
  const api = createManagementApiClient(
    async () =>
      new Response(JSON.stringify(retained), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
  );
  const { data: run } = await api.GET('/api/v1/factory-runs/{factory_run_id}', {
    params: { path: { factory_run_id: original.id } },
  });
  if (!run) throw new Error('Run details must be returned');
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(alert.textContent).toContain(
    'Budget exceeded: Tokens. Recorded: 3200093; limit: 3000000.',
  );
  expect(alert.textContent).toContain('implementation');
  expect(
    within(alert).getByRole('link', { name: 'Open failed step' }).getAttribute('href'),
  ).toContain('coder-attempt');
  expect(alert.textContent).not.toContain('Detailed rejection metadata was not retained');
});

it.each([
  [
    'check_dependency_unavailable',
    'Verification reported a missing or unavailable module',
    undefined,
  ],
  ['check_process_denied', 'The sandbox denied starting a subprocess (EPERM/EACCES)', undefined],
  [
    'check_process_denied',
    'The sandbox denied starting a subprocess (EPERM/EACCES)',
    'environment_failure',
  ],
])(
  'retains the specific Reviewer cause %s after reloading Run details (%#)',
  async (reason, message, blocker) => {
    const original = runFixture();
    const retained = {
      ...original,
      state: 'completed',
      diagnostics: {
        ...original.diagnostics,
        completion: {
          terminal: 'review_environment_unavailable',
          node_attempt_id: 'review-gate',
          node: 'review_environment_gate',
          outcome: 'blocked',
          kind: 'failure',
          command_status: 'environment_unavailable',
          preparation_failure: reason,
          public_check_failures: [
            {
              command: 'project-check --verify',
              exit_code: -1,
              diagnostic: blocker ? undefined : 'Tool reported EIO while opening its input',
              blocker_reason: blocker,
            },
          ],
        },
      },
    };
    const api = createManagementApiClient(
      async () =>
        new Response(JSON.stringify(retained), {
          status: 200,
          headers: { 'content-type': 'application/json' },
        }),
    );
    for (let reload = 0; reload < 2; reload++) {
      const { data: run } = await api.GET('/api/v1/factory-runs/{factory_run_id}', {
        params: { path: { factory_run_id: original.id } },
      });
      if (!run) throw new Error('Run details must be returned');
      const view = render(
        <RouterProvider
          router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
        />,
      );
      const alert = screen.getByRole('alert');
      expect(alert.textContent).toContain('Run outcome: blocked');
      expect(alert.textContent).toContain(message);
      expect(within(alert).getByText('project-check --verify')).toBeTruthy();
      expect(
        within(alert).getByText(
          blocker
            ? 'The execution environment could not complete this check.'
            : 'Tool reported EIO while opening its input',
        ),
      ).toBeTruthy();
      expect(alert.textContent).not.toContain('Run outcome: completed');
      view.unmount();
    }
  },
);

it.each([
  [undefined, 'The execution journal failed verification. The step result was not accepted.'],
  ['sensitive_material', 'The execution journal contains data that was not safely redacted.'],
  ['invalid_format', 'The execution journal contains an invalid or oversized record.'],
  ['invalid_sequence', 'The execution journal has an invalid event order or timestamp.'],
  ['integrity_mismatch', 'The execution journal does not match its provenance.'],
])('shows execution journal refusal %s after loading Run details', async (detail, message) => {
  const original = runFixture();
  const retained = {
    ...original,
    state: 'stopped',
    diagnostics: {
      ...original.diagnostics,
      flow_failure: {
        flow_run_id: 'flow-instance',
        cycle_id: 'cycle-instance',
        node: 'implementation',
        phase: 'node_execution',
        reason: { kind: 'execution_trace_invalid', detail },
      },
    },
  };
  const api = createManagementApiClient(
    async () =>
      new Response(JSON.stringify(retained), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      }),
  );
  const { data: run } = await api.GET('/api/v1/factory-runs/{factory_run_id}', {
    params: { path: { factory_run_id: original.id } },
  });
  if (!run) throw new Error('Run details must be returned');
  render(
    <RouterProvider
      router={createMemoryRouter([{ path: '/', element: <FactoryRunSummary run={run} /> }])}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(alert.textContent).toContain(message);
  expect(alert.textContent).toContain('implementation');
  expect(within(alert).getByText('Execution blocked')).toBeTruthy();
});
