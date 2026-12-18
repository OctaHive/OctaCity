// @vitest-environment jsdom
import { triageCompletion } from '../../../tests/fixtures/factoryTriage';
import { QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import { createConsoleQueryClient, queryKeys } from '../../app/query';
import { readyRunRead, configurationFixture, runFixture } from '../../../tests/fixtures/factory';
import { factoryApi, type FactoryApi } from './api';
import { ManagementApiError } from '../../api/client';
import { FactoryRunDiagnostics } from './FactoryRunDiagnostics';
import { issueCodeReviewList } from '../../api/issueCodeReviewList';
import { reviewFixture } from '../../../tests/fixtures/issueCodeReviews';

afterEach(cleanup);

it.each(['original', 'rework', 'legacy'] as const)(
  'discovers continuation only while useful for a %s Run',
  async (kind) => {
    vi.useFakeTimers();
    const run = runFixture();
    run.state = 'completed';
    if (kind === 'rework') run.source = 'delivery-pr-rework';
    run.issue_association = {
      issue_id: 'issue-42',
      project_id: run.project_id,
      run_id: run.id,
      work_id: run.work_id,
      request_id: null,
      requirements_version: 1,
    };
    run.diagnostics.completion = {
      terminal: 'sent_for_review',
      node: 'publish_pull_request',
      node_attempt_id: 'publication-attempt',
      outcome: 'published',
      kind: 'success',
      command_status: null,
      published_pr: kind !== 'rework',
    };
    let registered = false;
    const list = vi.spyOn(issueCodeReviewList, 'list').mockImplementation(async () => ({
      observation: 'issue-code-review-membership-v1',
      next_cursor: null,
      items: !registered
        ? []
        : [
            {
              ...reviewFixture(),
              continuation: {
                state: 'waiting_review',
                origin_run_id: kind === 'original' ? run.id : 'original',
                reasons: [],
                runs:
                  kind === 'original'
                    ? []
                    : [{ run_id: run.id, state: 'completed', head: 'base', reasons: [] }],
              },
            },
          ],
    }));
    const api = {
      ...factoryApi,
      getConfiguration: vi.fn(async () => configurationFixture()),
      listDiagnostics: vi.fn(async () => ({ next_cursor: null, items: [] })),
    };
    const router = createMemoryRouter([
      { path: '*', element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} /> },
    ]);
    try {
      render(
        <QueryClientProvider client={createConsoleQueryClient()}>
          <RouterProvider router={router} />
        </QueryClientProvider>,
      );
      await act(() => vi.advanceTimersByTimeAsync(10));
      expect(list).toHaveBeenCalledTimes(1);
      await act(() => vi.advanceTimersByTimeAsync(75_000));
      expect(screen.queryByRole('region', { name: 'Delivery continuation' })).toBeNull();
      if (kind === 'legacy') {
        await act(() => vi.advanceTimersByTimeAsync(60_010));
        const reads = list.mock.calls.length;
        await act(() => vi.advanceTimersByTimeAsync(600_000));
        expect(list).toHaveBeenCalledTimes(reads);
        return;
      }
      registered = true;
      await act(() => vi.advanceTimersByTimeAsync(60_010));
      expect(screen.getByRole('region', { name: 'Delivery continuation' })).toBeTruthy();
    } finally {
      list.mockRestore();
      vi.useRealTimers();
    }
  },
);

it.each(['without outage', 'cached pending result', 'cached commit without proof'] as const)(
  'opens an old rework Run with its own verification while the PR is on a newer head (%s)',
  async (scenario) => {
    vi.useFakeTimers();
    const run = runFixture();
    const verified = 'a'.repeat(40);
    run.source = 'delivery-pr-rework';
    run.issue_association = {
      issue_id: 'issue-42',
      project_id: run.project_id,
      run_id: run.id,
      work_id: run.work_id,
      request_id: null,
      requirements_version: 1,
    };
    const review = reviewFixture();
    review.observation!.url = 'https://github.com/team/repo/pull/42';
    const pending = {
      ...(scenario !== 'without outage' && { verified_commit: verified }),
      ...(scenario !== 'cached commit without proof' && { result_pending: true }),
    };
    let unavailable = false;
    let resultAvailable = false;
    const list = vi.spyOn(issueCodeReviewList, 'list').mockImplementation(async () => {
      if (unavailable)
        throw new ManagementApiError({
          status: 503,
          code: 'unavailable',
          message: 'A required server dependency is unavailable',
          requestId: null,
          retryAfterMilliseconds: null,
        });
      return {
        observation: 'issue-code-review-membership-v1',
        next_cursor: null,
        items: [
          {
            ...review,
            continuation: {
              state: 'merged',
              head: 'b'.repeat(40),
              reasons: [],
              runs: [
                {
                  run_id: run.id,
                  state: 'completed',
                  head: 'c'.repeat(40),
                  reasons: [],
                  ...(resultAvailable
                    ? {
                        verified_commit: verified,
                        summary: 'failed' as const,
                        verification: {
                          protected_checks_passed: true,
                          passed_public_targets: ['ui:unit'],
                        },
                      }
                    : pending),
                },
              ],
            },
          },
        ],
      };
    });
    const client = createConsoleQueryClient();
    const api = {
      ...factoryApi,
      getConfiguration: vi.fn(async () => configurationFixture()),
      listDiagnostics: vi.fn(async () => ({ next_cursor: null, items: [] })),
    };
    const router = createMemoryRouter([
      { path: '*', element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} /> },
    ]);
    try {
      render(
        <QueryClientProvider client={client}>
          <RouterProvider router={router} />
        </QueryClientProvider>,
      );
      await act(() => vi.advanceTimersByTimeAsync(10));
      const panel = screen.getByRole('region', { name: 'Delivery continuation' });
      expect(list).toHaveBeenCalledWith(
        run.project_id,
        'issue-42',
        null,
        expect.any(AbortSignal),
        run.id,
      );
      const pendingMessage =
        'The publication result is temporarily unavailable. This view will retry.';
      if (scenario === 'without outage') {
        expect(within(panel).queryByRole('link', { name: verified })).toBeNull();
        expect(within(panel).getByText(pendingMessage)).toBeTruthy();
        resultAvailable = true;
        await act(() => vi.advanceTimersByTimeAsync(15_010));
      } else {
        unavailable = true;
        await act(async () => {
          await client.invalidateQueries({
            queryKey: queryKeys.issuePrContinuation(run.project_id, 'issue-42', run.id),
          });
        });
        await act(() => vi.advanceTimersByTimeAsync(46_000));
        expect(list).toHaveBeenCalledTimes(5);
        expect(within(panel).getByRole('link', { name: verified })).toBeTruthy();
        expect(within(panel).getByText(pendingMessage)).toBeTruthy();
        await act(() => vi.advanceTimersByTimeAsync(58_000));
        expect(list).toHaveBeenCalledTimes(5);
        unavailable = false;
        resultAvailable = true;
        await act(() => vi.advanceTimersByTimeAsync(2_000));
        expect(list).toHaveBeenCalledTimes(6);
      }
      expect(within(panel).queryByText(pendingMessage)).toBeNull();
      expect(within(panel).getByRole('link', { name: verified }).getAttribute('href')).toBe(
        `https://github.com/team/repo/commit/${verified}`,
      );
      expect(
        within(panel).getByText('The verification summary could not be confirmed on the PR.'),
      ).toBeTruthy();
      expect(within(panel).getByText('Protected checks passed')).toBeTruthy();
      expect(within(panel).getByText('ui:unit')).toBeTruthy();
    } finally {
      list.mockRestore();
      vi.useRealTimers();
    }
  },
);

const deniedReviewerCheck =
  'The sandbox denied starting a subprocess (EPERM/EACCES). Check the executor policy.';

it.each([
  [true, 'baseline_failure', null, 'The same check failed on the original revision.', 'v2'],
  [
    false,
    'environment_failure',
    'check_execution_failed',
    'The execution environment could not complete this check.',
    'v2',
  ],
  [
    true,
    'environment_failure',
    'check_dependency_unavailable',
    'The execution environment could not complete this check.',
    'v2',
  ],
  [true, null, 'check_process_denied', deniedReviewerCheck, 'v2'],
  [true, null, 'check_process_denied', deniedReviewerCheck, 'v1'],
] as const)(
  'opens the exact check reason (first page: %s, blocker: %s, preparation: %s)',
  async (onFirstPage, blocker_reason, preparation_failure, message, receiptVersion) => {
    const run = runFixture();
    run.state = 'completed';
    const reviewer = blocker_reason === null;
    const gate = reviewer ? 'review_environment_gate' : 'implementation_result_gate';
    const build = reviewer ? 'reviewer-build' : 'coder-build';
    const check = blocker_reason && {
      command: 'project test',
      exit_code: blocker_reason === 'baseline_failure' ? 1 : 127,
      blocker_reason,
    };
    const checks = {
      command_status:
        blocker_reason === 'baseline_failure' ? null : ('environment_unavailable' as const),
      ...(preparation_failure ? { preparation_failure } : {}),
    };
    run.diagnostics.completion = {
      terminal: reviewer ? 'review_environment_unavailable' : 'implementation_checks_unavailable',
      node_attempt_id: 'terminal-gate',
      node: gate,
      outcome: 'blocked',
      kind: 'failure',
      ...checks,
      ...(check ? { public_check_failures: [check] } : {}),
    };
    run.diagnostics.failure_context = {
      node_attempt_id: reviewer ? 'reviewer-attempt' : 'coder-attempt',
      node: reviewer ? 'review' : 'implementation',
      build_id: build,
      definition: { id: 'flow', version: 1, digest: 'c'.repeat(64) },
      node_index: 1,
      limits: [],
    };
    const completion = {
      ...triageCompletion('eligibility'),
      id: 'terminal-completion',
      node_attempt_id: 'terminal-gate',
      node_key: gate,
      output_schema: {
        identity: 'factory.review-environment',
        version: receiptVersion,
        digest: 'a'.repeat(64),
      },
      ...(receiptVersion === 'v2'
        ? {
            check_diagnostics: {
              ...checks,
              public_check_failures: check
                ? [{ ...check, diagnostic: 'The exact completion details.' }]
                : [],
            },
          }
        : {}),
    };
    const listDiagnostics = vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection) => ({
      next_cursor: collection === 'node-completions' && !onFirstPage ? 'next-completions' : null,
      items:
        collection === 'node-completions'
          ? [
              {
                kind: 'node_completion',
                record: { ...completion, id: 'older-completion', node_attempt_id: 'older-gate' },
              },
              ...(onFirstPage ? [{ kind: 'node_completion' as const, record: completion }] : []),
            ]
          : [],
    }));
    const api = {
      ...factoryApi,
      getConfiguration: vi.fn(async () => configurationFixture()),
      listDiagnostics,
    };
    function openRun(search = '') {
      const router = createMemoryRouter(
        [
          {
            path: '*',
            element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} />,
          },
        ],
        { initialEntries: [`/factory/${run.id}${search}`] },
      );
      const view = render(
        <QueryClientProvider client={createConsoleQueryClient()}>
          <RouterProvider router={router} />
        </QueryClientProvider>,
      );
      return { router, unmount: view.unmount };
    }
    const { router, unmount } = openRun();
    expect(screen.getByRole('link', { name: 'Open execution Build' }).getAttribute('href')).toBe(
      `/builds/${build}`,
    );
    await userEvent.click(screen.getByRole('link', { name: 'Open step diagnostics' }));
    const search = new URLSearchParams(router.state.location.search);
    expect(search.get('diagnostic')).toBe('node-completions');
    expect(search.get('node_attempt_id')).toBe('terminal-gate');
    const journalRegion = screen.getByRole('region', { name: 'Execution journal' });
    const journal = within(journalRegion);
    const summary = within(screen.getByRole('alert'));
    expect(await journal.findByText(message)).toBeTruthy();
    expect(summary.getByText(message)).toBeTruthy();
    for (const view of [summary, journal]) {
      expect(
        view.queryByText(/Verification could not produce a trustworthy test result/),
      ).toBeNull();
      if (preparation_failure === 'check_dependency_unavailable') {
        expect(
          view.getByText(/Verification reported a missing or unavailable module/),
        ).toBeTruthy();
      }
    }
    expect(journalRegion.contains(document.activeElement)).toBe(true);
    expect(document.activeElement?.textContent).toContain(message);
    expect(
      journal
        .getByRole('button', { name: 'Inspect record · older-completion' })
        .getAttribute('aria-pressed'),
    ).toBe('false');
    if (onFirstPage) {
      expect(
        journal
          .getByRole('button', { name: 'Inspect record · terminal-completion' })
          .getAttribute('aria-pressed'),
      ).toBe('true');
      if (check) expect(journal.getByText('The exact completion details.')).toBeTruthy();
    }
    if (receiptVersion === 'v1') {
      await userEvent.click(
        journal.getByRole('button', { name: 'Inspect record · terminal-completion' }),
      );
      expect(new URLSearchParams(router.state.location.search).get('diagnostic_id')).toBe(
        'terminal-completion',
      );
      expect.soft(journal.queryByText(message)?.textContent).toBe(message);

      await userEvent.click(
        journal.getByRole('button', { name: 'Inspect record · older-completion' }),
      );
      expect(journal.queryByText(message)).toBeNull();

      unmount();
      openRun('?diagnostic=node-completions&diagnostic_id=terminal-completion');
      const opened = within(screen.getByRole('region', { name: 'Execution journal' }));
      expect(
        (
          await opened.findByRole('button', { name: 'Inspect record · terminal-completion' })
        ).getAttribute('aria-pressed'),
      ).toBe('true');
      expect(opened.queryByText(message)?.textContent).toBe(message);
    }
  },
);

it('shows a stop and a pending usage observation only on their exact attempts', async () => {
  const run = { ...runFixture(), state: 'stopped' as const, updated_at_unix_ms: 110 };
  const stopped = 'attempt-timeout';
  Object.assign(run.diagnostics, {
    execution_failure: {
      node_attempt_id: stopped,
      node: 'verify_candidate',
      build_id: null,
      rejection: {
        kind: 'string_bytes',
        path: '/conclusion',
        minimum: 1,
        maximum: 1024,
        actual: 1240,
      },
    },
  });
  const id = 'b'.repeat(64);
  const active = {
    factory_run_id: run.id,
    flow_run_id: 'flow',
    cycle_id: 'cycle',
    node_kind: 'build_command' as const,
    execution: { kind: 'built_in' as const },
    input_digest: 'c'.repeat(64),
    number: 1,
    retry_of: null,
    active: true,
    retryable: false,
    started_at: 1,
    deadline: 100,
  };
  const api = {
    ...factoryApi,
    getConfiguration: vi.fn(async () => configurationFixture()),
    listDiagnostics: vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection) => ({
      next_cursor: null,
      items:
        collection === 'node-attempts'
          ? [
              {
                kind: 'node_attempt',
                record: {
                  id: stopped,
                  factory_run_id: run.id,
                  flow_run_id: 'flow',
                  cycle_id: 'cycle',
                  node_key: 'verify_candidate',
                  node_kind: 'build_command',
                  execution: { kind: 'built_in' },
                  input_digest: 'a'.repeat(64),
                  number: 1,
                  retry_of: null,
                  active: false,
                  retryable: true,
                  started_at: 1,
                  deadline: 100,
                },
              },
              {
                kind: 'node_attempt',
                record: {
                  ...active,
                  id: 'await-usage',
                  node_key: 'await_usage',
                  wait_reason: 'awaiting_terminal_usage',
                },
              },
              {
                kind: 'node_attempt',
                record: { ...active, id: 'independent', node_key: 'independent' },
              },
              {
                kind: 'node_attempt',
                record: {
                  ...active,
                  id: 'missing-execution',
                  node_key: 'missing_execution',
                  wait_reason: 'retained_execution_unavailable',
                },
              },
            ]
          : collection === 'node-stops'
            ? [
                {
                  kind: 'node_stop',
                  record: {
                    id,
                    node_attempt_id: stopped,
                    reason: { kind: 'execution_failed' },
                    rejection: {
                      kind: 'string_bytes',
                      path: '/conclusion',
                      minimum: 1,
                      maximum: 1024,
                      actual: 1240,
                    },
                    observed_at: 110,
                    execution: null,
                    usage: {
                      attempts: 0,
                      elapsed_millis: 109,
                      tokens: 0,
                      cost_micro_units: 0,
                      output_bytes: 0,
                    },
                  },
                },
              ]
            : [],
    })),
  };
  const router = createMemoryRouter([
    { path: '*', element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} /> },
  ]);
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  const row = within(await screen.findByRole('row', { name: /verify_candidate/ }));
  const failure = await screen.findByRole('alert', { name: 'Why execution stopped' });
  expect(failure.textContent).toContain('conclusion');
  expect(failure.textContent).toContain('1240 UTF-8 bytes');
  expect(failure.textContent).toContain('1–1024');
  expect(
    within(failure).getByRole('link', { name: 'Open failed step' }).getAttribute('href'),
  ).toContain(stopped);
  expect(await row.findByText('Stop observed after the deadline')).toBeTruthy();
  expect(row.getByText('Retry eligible')).toBeTruthy();
  expect(row.queryByText('Completed record')).toBeNull();
  const awaiting = within(await screen.findByRole('row', { name: /await_usage/ }));
  expect(awaiting.getByText('Execution stopped. Waiting for verified usage.')).toBeTruthy();
  expect(awaiting.queryByText('Completed record')).toBeNull();
  const independent = within(await screen.findByRole('row', { name: /independent/ }));
  expect(independent.getByText('Active attempt')).toBeTruthy();
  const missing = within(await screen.findByRole('row', { name: /missing_execution/ }));
  expect(
    missing.getByText(/The execution environment saved for this Run is unavailable/),
  ).toBeTruthy();
  expect(missing.queryByText('Active attempt')).toBeNull();
  await userEvent.click(row.getByRole('link', { name: 'View stop details' }));
  const params = new URLSearchParams(router.state.location.search);
  expect(params.get('diagnostic_id')).toBe(id);
  expect(params.get('node_attempt_id')).toBe(stopped);
});

it('reads pinned arbitrary nodes and distinguishes a typed advisory signal from an authoritative Decision', async () => {
  const run = runFixture();
  const configuration = configurationFixture();
  const root = configuration.configuration.flow.closure.definitions[0]!;
  root.nodes[0]!.key = 'operator_arbitrary_step';
  const reference = configuration.configuration.admission_policy;
  const listDiagnostics = vi.fn<FactoryApi['listDiagnostics']>(async (_id, collection) => {
    if (collection === 'node-attempts')
      return {
        next_cursor: null,
        items: [
          {
            kind: 'node_attempt',
            record: {
              id: 'node-a',
              factory_run_id: run.id,
              flow_run_id: 'flow-a',
              cycle_id: 'cycle-a',
              node_key: 'operator_arbitrary_step',
              node_kind: 'reasoning',
              input_digest: 'a'.repeat(64),
              execution: { kind: 'built_in' },
              number: 1,
              retry_of: null,
              retryable: false,
              active: true,
              started_at: 1,
              deadline: 100,
            },
          },
          {
            kind: 'node_attempt',
            record: {
              id: 'retry-node',
              factory_run_id: run.id,
              flow_run_id: 'flow-a',
              cycle_id: 'cycle-a',
              node_key: 'another_arbitrary_node',
              node_kind: 'reasoning',
              input_digest: 'a'.repeat(64),
              execution: { kind: 'built_in' },
              number: 1,
              retry_of: null,
              retryable: true,
              active: false,
              started_at: 1,
              deadline: 100,
            },
          },
          {
            kind: 'node_attempt',
            record: {
              id: 'join-node',
              factory_run_id: run.id,
              flow_run_id: 'flow-a',
              cycle_id: 'cycle-a',
              node_key: 'wait_for_declared_inputs',
              node_kind: 'join',
              input_digest: 'a'.repeat(64),
              execution: { kind: 'built_in' },
              number: 1,
              retry_of: null,
              retryable: false,
              active: true,
              started_at: 1,
              deadline: 100,
            },
          },
        ],
      };
    if (collection === 'flow-runs')
      return {
        next_cursor: null,
        items: [
          {
            kind: 'flow_run',
            record: {
              id: 'flow-a',
              factory_run_id: run.id,
              definition: root.reference,
              parent: null,
            },
          },
          {
            kind: 'flow_run',
            record: {
              id: 'nested-flow',
              factory_run_id: run.id,
              definition: root.reference,
              parent: { flow_run_id: 'flow-a', node_attempt_id: 'node-a' },
            },
          },
        ],
      };
    if (collection === 'decision-signals')
      return {
        next_cursor: null,
        items: [
          {
            kind: 'domain_fact',
            record: {
              id: 'receipt-diagnostic',
              flow_run_id: 'flow-a',
              cycle_id: 'cycle-a',
              node_attempt_id: 'node-a',
              input_digest: 'b'.repeat(64),
              observed_at: 2,
              facts: Object.assign(
                {
                  kind: 'decision_signal' as const,
                  subject: {
                    project_id: run.project_id,
                    repository_id: 'repo',
                    base_revision: 'base',
                  },
                  id: 'receipt',
                  request_id: 'request',
                  receipt_digest: 'c'.repeat(64),
                  input_digest: 'd'.repeat(64),
                  frozen_input_digest: 'e'.repeat(64),
                  question_set: reference,
                  probability_semantics: reference,
                  provider: reference,
                  adapter: reference,
                  model: reference,
                  policy: reference,
                  state: 'completed' as const,
                  purpose: 'routing' as const,
                  mode: 'shadow' as const,
                  fallback: 'escalate' as const,
                  answers: [
                    {
                      question: reference,
                      value: {
                        FiniteChoice: {
                          selected: 'accept',
                          selected_probability: 900000,
                          runner_up_probability: 100000,
                        },
                      },
                    },
                  ],
                  consumption: {
                    baseline: { Route: 'declared_baseline' },
                    recommendation: { Route: 'accept' },
                    final_disposition: { Route: 'declared_baseline' },
                    kind: 'Shadow' as const,
                  },
                },
                { provider_payload: 'private provider prompt', reasoning: 'hidden reasoning' },
              ),
            },
          },
        ],
      };
    return { items: [], next_cursor: null };
  });
  const api = {
    ...factoryApi,
    getConfiguration: vi.fn(async () => configuration),
    listDiagnostics,
  };
  const router = createMemoryRouter(
    [{ path: '*', element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} /> }],
    { initialEntries: [`/factory/${run.id}`] },
  );
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  expect(await screen.findByRole('table', { name: 'Node Attempts' })).toBeTruthy();
  expect(await screen.findByRole('region', { name: 'Run overview' })).toBeTruthy();
  expect(screen.getByRole('region', { name: 'Execution journal' })).toBeTruthy();
  expect(screen.queryByText('a'.repeat(64))).toBeNull();
  await userEvent.click(screen.getByRole('button', { name: 'Inspect record · node-a' }));
  expect(await screen.findByText('a'.repeat(64))).toBeTruthy();
  expect((await screen.findAllByText('Active attempt')).length).toBeGreaterThan(0);
  expect(screen.getByText('Retry eligible')).toBeTruthy();
  expect(screen.getByText('Pending join')).toBeTruthy();
  expect(await screen.findByRole('img', { name: 'Nested Flow Runs' })).toBeTruthy();
  const runtime = await screen.findByRole('table', { name: 'Nested Flow Runs' });
  expect(within(runtime).getByText('nested-flow')).toBeTruthy();
  expect(within(runtime).getByText('Root Flow')).toBeTruthy();
  expect(within(runtime).getByText('Nested Flow')).toBeTruthy();
  expect(within(runtime).getByText('flow-a → node-a')).toBeTruthy();
  expect(await screen.findAllByText('operator_arbitrary_step')).not.toHaveLength(0);
  expect(api.getConfiguration).toHaveBeenCalledWith(
    run.configuration_id,
    run.configuration_version,
    expect.any(AbortSignal),
  );
  await userEvent.click(screen.getByRole('combobox', { name: 'Diagnostic collection' }));
  await userEvent.click(screen.getByRole('option', { name: 'Decision Signals' }));
  expect(
    await screen.findByText(
      'Signals are observations. Only the recorded program disposition is authoritative.',
    ),
  ).toBeTruthy();
  await userEvent.click(
    await screen.findByRole('button', { name: 'Inspect record · receipt-diagnostic' }),
  );
  expect(await screen.findByText('900000')).toBeTruthy();
  expect(screen.queryByText('private provider prompt')).toBeNull();
  expect(screen.queryByText('hidden reasoning')).toBeNull();
  expect(router.state.location.search).toContain('diagnostic=decision-signals');
  expect(router.state.location.search).not.toContain('accept');
  await userEvent.click(screen.getByText('Pinned definition closure', { selector: 'summary' }));
  expect(
    await screen.findByRole('heading', { name: 'Declared node permission ceilings' }),
  ).toBeTruthy();
});

it('reopens an exact diagnostic from a later bounded page without scanning earlier history', async () => {
  const run = runFixture();
  const listDiagnostics = vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection, cursor) => {
    if (collection !== 'node-attempts') return { items: [], next_cursor: null };
    return {
      items: [
        {
          kind: 'node_attempt',
          record: {
            id: cursor === 'after-first' ? 'later-node' : 'earlier-node',
            factory_run_id: run.id,
            flow_run_id: 'flow-a',
            cycle_id: 'cycle-a',
            node_key: 'arbitrary',
            node_kind: 'reasoning',
            input_digest: cursor === 'after-first' ? 'f'.repeat(64) : 'a'.repeat(64),
            execution: { kind: 'built_in' },
            number: 1,
            retry_of: null,
            retryable: false,
            active: false,
            started_at: 1,
            deadline: 100,
          },
        },
      ],
      next_cursor: null,
    };
  });
  const api = {
    ...factoryApi,
    getConfiguration: vi.fn(async () => configurationFixture()),
    listDiagnostics,
  };
  const router = createMemoryRouter(
    [{ path: '*', element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} /> }],
    {
      initialEntries: [
        `/factory/${run.id}?diagnostic=node-attempts&diagnostic_after=after-first&diagnostic_id=later-node`,
      ],
    },
  );
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  expect(await screen.findByText('f'.repeat(64))).toBeTruthy();
  expect(listDiagnostics).toHaveBeenCalledWith(
    run.id,
    'node-attempts',
    'after-first',
    expect.any(AbortSignal),
  );
});

it('identifies unavailable historical signal metadata without inventing purpose or confidence', async () => {
  const run = runFixture();
  const configuration = configurationFixture();
  const reference = configuration.configuration.admission_policy;
  const listDiagnostics = vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection) => ({
    items:
      collection !== 'decision-signals'
        ? []
        : [
            {
              kind: 'domain_fact',
              record: {
                id: 'historical-signal',
                flow_run_id: 'flow-a',
                cycle_id: 'cycle-a',
                node_attempt_id: 'node-a',
                input_digest: 'a'.repeat(64),
                observed_at: 1,
                facts: {
                  kind: 'decision_signal',
                  subject: {
                    project_id: run.project_id,
                    repository_id: 'repository',
                    base_revision: 'base',
                  },
                  id: 'receipt',
                  request_id: 'request',
                  receipt_digest: 'b'.repeat(64),
                  input_digest: 'c'.repeat(64),
                  frozen_input_digest: 'd'.repeat(64),
                  question_set: reference,
                  probability_semantics: reference,
                  provider: reference,
                  adapter: reference,
                  model: reference,
                  policy: reference,
                  state: 'completed',
                  consumption: {
                    baseline: { Route: 'baseline' },
                    recommendation: null,
                    final_disposition: { Route: 'baseline' },
                    kind: 'Shadow',
                  },
                },
              },
            },
          ],
    next_cursor: null,
  }));
  const router = createMemoryRouter(
    [
      {
        path: '*',
        element: (
          <FactoryRunDiagnostics
            runRead={readyRunRead}
            api={{ ...factoryApi, listDiagnostics, getConfiguration: async () => configuration }}
            run={run}
          />
        ),
      },
    ],
    {
      initialEntries: [
        `/factory/${run.id}?diagnostic=decision-signals&diagnostic_id=historical-signal`,
      ],
    },
  );
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  expect(
    await screen.findByText('Some signal metadata is unavailable in this historical record.'),
  ).toBeTruthy();
  expect(screen.queryByText('routing')).toBeNull();
});

it.each(['node-attempts', 'node-completions', 'node-stops'] as const)(
  'reports a failed %s dependency even when another journal is selected, and retries it',
  async (failed) => {
    const run = runFixture();
    let unavailable = true;
    const api = {
      ...factoryApi,
      getConfiguration: vi.fn(async () => configurationFixture()),
      listDiagnostics: vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection) => {
        if (collection === failed && unavailable)
          throw new ManagementApiError({
            code: 'unavailable',
            message: 'safe dependency failure',
            requestId: 'dependency-correlation',
            status: 503,
            retryAfterMilliseconds: null,
          });
        return { items: [], next_cursor: null };
      }),
    };
    const router = createMemoryRouter(
      [
        {
          path: '*',
          element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} />,
        },
      ],
      { initialEntries: [`/factory/${run.id}?diagnostic=audit`] },
    );
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    expect(await screen.findByText('safe dependency failure')).toBeTruthy();
    expect(screen.getByText('Request ID: dependency-correlation')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Request cancellation' })).toHaveProperty(
      'disabled',
      false,
    );
    unavailable = false;
    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await expect.poll(() => screen.queryByText('safe dependency failure')).toBeNull();
  },
);

it('does not label a stopped attempt as merely recorded when stop details are unavailable', async () => {
  const run = runFixture();
  const api = {
    ...factoryApi,
    getConfiguration: vi.fn(async () => configurationFixture()),
    listDiagnostics: vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection) => {
      if (collection === 'node-stops')
        throw new ManagementApiError({
          code: 'unavailable',
          message: 'safe stop failure',
          requestId: 'stop-correlation',
          status: 503,
          retryAfterMilliseconds: null,
        });
      if (collection === 'node-attempts')
        return {
          items: [
            {
              kind: 'node_attempt',
              record: {
                id: 'stopped-node',
                factory_run_id: run.id,
                flow_run_id: 'flow-a',
                cycle_id: 'cycle-a',
                node_key: 'arbitrary',
                node_kind: 'reasoning',
                input_digest: 'a'.repeat(64),
                execution: { kind: 'built_in' },
                number: 1,
                retry_of: null,
                retryable: false,
                active: false,
                started_at: 1,
                deadline: 100,
              },
            },
          ],
          next_cursor: null,
        };
      return { items: [], next_cursor: null };
    }),
  };
  const router = createMemoryRouter([
    { path: '*', element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} /> },
  ]);
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await screen.findByText('safe stop failure');
  const nodes = screen.getByRole('table', { name: 'Node Attempts' });
  expect(within(nodes).getByText('Execution details unavailable')).toBeTruthy();
  expect(within(nodes).queryByText('Recorded attempt')).toBeNull();
});

it('copies a later-page Flow link with its cursor and filters and reopens the selected record', async () => {
  const run = runFixture();
  const root = configurationFixture().configuration.flow.closure.definitions[0]!.reference;
  const api = {
    ...factoryApi,
    getConfiguration: vi.fn(async () => configurationFixture()),
    listDiagnostics: vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection, cursor) =>
      collection === 'flow-runs'
        ? {
            items: [
              {
                kind: 'flow_run',
                record: {
                  id: cursor === 'after-root' ? 'later-flow' : 'root-flow',
                  factory_run_id: run.id,
                  definition: {
                    ...root,
                    digest: cursor === 'after-root' ? 'e'.repeat(64) : root.digest,
                  },
                  parent:
                    cursor === 'after-root'
                      ? { flow_run_id: 'root-flow', node_attempt_id: 'parent-node' }
                      : null,
                },
              },
            ],
            next_cursor: cursor === 'after-root' ? null : 'after-root',
          }
        : { items: [], next_cursor: null },
    ),
  };
  const mount = (url: string) => {
    const router = createMemoryRouter(
      [
        {
          path: '*',
          element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} />,
        },
      ],
      { initialEntries: [url] },
    );
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    return router;
  };
  const router = mount(`/factory/${run.id}?state=waiting&source=manual`);
  await screen.findByRole('link', { name: 'root-flow' });
  const hierarchy = screen.getByRole('heading', { name: 'Nested Flow Runs' }).closest('section')!;
  await userEvent.click(
    within(hierarchy).getByRole('button', { name: 'Load more diagnostic records' }),
  );
  const later = await screen.findByRole('link', { name: 'later-flow' });
  const copied = later.getAttribute('href')!;
  const search = new URL(copied, 'https://console.example').searchParams;
  expect(search.get('diagnostic_after')).toBe('after-root');
  expect(search.get('state')).toBe('waiting');
  expect(search.get('source')).toBe('manual');
  await userEvent.click(later);
  expect(await screen.findByText('e'.repeat(64))).toBeTruthy();
  expect(router.state.location.search).toContain('diagnostic_id=later-flow');
  cleanup();
  mount(copied);
  expect(await screen.findByText('e'.repeat(64))).toBeTruthy();
});

it.each(['v1', 'v2'] as const)(
  'opens retained %s assessments and preserves exact provenance without running agents or writes',
  assertRetainedTriage,
);

async function assertRetainedTriage(version: 'v1' | 'v2') {
  const run = runFixture();
  const acceptedProject = triageCompletion('eligibility', version);
  const acceptedAnalyst = triageCompletion('classification', version);
  const api = {
    ...factoryApi,
    getConfiguration: vi.fn(async () => configurationFixture()),
    respondNode: vi.fn(),
    retryNode: vi.fn(),
    cancelRun: vi.fn(),
    requestNodeOperation: vi.fn(),
    listDiagnostics: vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection) => ({
      items:
        collection === 'node-completions'
          ? [
              { kind: 'node_completion', record: acceptedProject },
              { kind: 'node_completion', record: acceptedAnalyst },
            ]
          : collection === 'effect-delivery'
            ? [
                {
                  kind: 'effect_delivery',
                  record: {
                    id: 'd'.repeat(64),
                    record_id: 'e'.repeat(64),
                    kind: 'work.status.projection',
                    input_digest: 'b'.repeat(64),
                    state: 'failed',
                    failure: 'exhausted',
                    attempt: 2,
                    available_at: 3,
                    recorded_at: 4,
                  },
                },
              ]
            : [],
      next_cursor: null,
    })),
  };
  const router = createMemoryRouter(
    [{ path: '*', element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} /> }],
    { initialEntries: [`/factory/${run.id}`] },
  );
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  expect(await screen.findByRole('heading', { name: 'Project assessment' })).toBeTruthy();
  expect(screen.getByRole('heading', { name: 'Systems analyst assessment' })).toBeTruthy();
  expect(
    await screen.findByText('Delivery budget exhausted; review the retained attempt'),
  ).toBeTruthy();
  expect(screen.getByRole('heading', { name: 'Reporter delivery' })).toBeTruthy();
  const result = screen.getByRole('region', { name: 'Retained triage results' });
  const provenance = within(result).getAllByRole('link', { name: 'Inspect stage provenance' });
  const url = new URL(provenance[0]!.getAttribute('href')!, 'http://console.test');
  expect(url.searchParams.get('node_attempt_id')).toBe('original-eligibility-agent-attempt');
  expect(url.searchParams.get('diagnostic_id')).toBe('original-eligibility-agent-attempt');
  expect(url.searchParams.get('flow_run_id')).toBe('source-flow');
  expect(url.searchParams.get('cycle_id')).toBe('source-cycle');
  expect(url.searchParams.get('diagnostic')).toBe('calls');
  expect(within(result).getByText('original-eligibility-context')).toBeTruthy();
  expect(within(result).getByText('original-classification-context')).toBeTruthy();
  expect(within(result).getByText('original-eligibility-profile')).toBeTruthy();
  expect(within(result).getByText('original-classification-profile')).toBeTruthy();
  expect(api.requestNodeOperation).not.toHaveBeenCalled();
  expect(api.respondNode).not.toHaveBeenCalled();
  expect(api.retryNode).not.toHaveBeenCalled();
  expect(api.cancelRun).not.toHaveBeenCalled();
}
