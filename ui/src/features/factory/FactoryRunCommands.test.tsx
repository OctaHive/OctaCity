// @vitest-environment jsdom
import { useState } from 'react';
import { QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, within, fireEvent, act, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import { ManagementApiError } from '../../api/client';
import {
  createConsoleQueryClient,
  OPERATOR_ATTENTION_REFRESH_MILLISECONDS,
  queryKeys,
} from '../../app/query';
import { readyRunRead, configurationFixture, runFixture } from '../../../tests/fixtures/factory';
import { factoryApi, type FactoryApi } from './api';
import { FactoryRunCommands } from './FactoryRunCommands';
import type { FactoryActionsApi } from '../../api/factoryActions';
import type { IssueResultPanelsApi } from '../../api/issueResults';

vi.mock('../../api/issueResults', async (importOriginal) => {
  const original = await importOriginal<typeof import('../../api/issueResults')>();
  const api = original.createIssueResultPanelsApi();
  return { ...original, createIssueResultPanelsApi: () => ({ ...api, artifacts: mockArtifacts }) };
});

const mockArtifacts = vi.hoisted(() => vi.fn<IssueResultPanelsApi['artifacts']>());

afterEach(() => {
  cleanup();
  mockArtifacts.mockReset();
  vi.useRealTimers();
});

it.each([
  { code: 'precondition_failed', status: 412 },
  { code: 'conflict', status: 409 },
] as const)(
  'offers only server-eligible retry and refreshes a $code conflict before fresh confirmation',
  async ({ code, status }) => {
    const run = runFixture();
    run.diagnostics.current_nodes = [];
    const retryNode = vi
      .fn<FactoryApi['retryNode']>()
      .mockRejectedValueOnce(
        new ManagementApiError({
          code,
          message: 'stale version',
          requestId: 'request-correlation',
          status,
          retryAfterMilliseconds: null,
        }),
      )
      .mockResolvedValue({
        run_id: run.id,
        state: 'waiting',
        version: 10,
        disposition: 'applied',
        cancellation_requested: false,
      });
    const attempt = {
      id: 'retryable-attempt',
      factory_run_id: run.id,
      flow_run_id: 'flow-a',
      cycle_id: 'cycle-a',
      node_key: 'arbitrary_retry_target',
      node_kind: 'reasoning' as const,
      number: 1,
      input_digest: 'a'.repeat(64),
      execution: { kind: 'built_in' as const },
      started_at: 1,
      deadline: 100,
      retry_of: null,
      retryable: true,
      active: false,
    };
    const refresh = vi.fn(async () => {});
    function Commands() {
      const [version, setVersion] = useState(run.version);
      return (
        <FactoryRunCommands
          runRead={readyRunRead}
          api={{ ...factoryApi, retryNode }}
          run={{ ...run, version }}
          attempts={[attempt]}
          flowRuns={[]}
          onRefresh={async () => {
            await refresh();
            setVersion(9);
          }}
        />
      );
    }
    const router = createMemoryRouter([{ path: '*', element: <Commands /> }]);
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    await userEvent.click(screen.getByRole('button', { name: 'Request node retry' }));
    await userEvent.click(
      within(await screen.findByRole('dialog')).getByRole('button', { name: 'Confirm command' }),
    );
    await userEvent.click(await screen.findByRole('button', { name: 'Refresh current data' }));
    expect(refresh).toHaveBeenCalledTimes(1);
    expect(retryNode).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('dialog')).toBeNull();
    await userEvent.click(screen.getByRole('button', { name: 'Request node retry' }));
    await userEvent.click(
      within(await screen.findByRole('dialog')).getByRole('button', { name: 'Confirm command' }),
    );
    expect(await screen.findByText('Command recorded.')).toBeTruthy();
    expect(retryNode.mock.calls[0]?.[2]['If-Match']).toBe('"2"');
    expect(retryNode.mock.calls[1]?.[2]['If-Match']).toBe('"9"');
    expect(retryNode.mock.calls[1]?.[2]['Idempotency-Key']).not.toBe(
      retryNode.mock.calls[0]?.[2]['Idempotency-Key'],
    );
  },
);

it.each(['escalation', 'delivery', 'promotion', 'abort'] as const)(
  'requests only the pinned %s disposition and keeps the private reason out of navigation',
  async (selectedOperation) => {
    const operation = selectedOperation === 'abort' ? 'escalation' : selectedOperation;
    const run = runFixture();
    if (selectedOperation === 'abort') run.diagnostics.human_actions = [];
    const subject = {
      exact: { project_id: run.project_id, repository_id: 'repository', base_revision: 'base' },
      candidate_revision: 'verified-candidate',
      changeset_digest: 'a'.repeat(64),
    };
    run.diagnostics.candidate = subject;
    run.diagnostics.latest_decision =
      selectedOperation === 'abort' ? null : { id: 'decision', outcome: 'accept', subject };
    const configuration = configurationFixture();
    const root = configuration.configuration.flow.closure.definitions[0]!;
    const node = root.nodes[0]!;
    node.key = `operator_gate_${operation}`;
    node.kind = 'human_gate';
    node.operator_requests =
      operation === 'escalation'
        ? {
            operation,
            outcomes:
              selectedOperation === 'abort' ? { abort: 'closed' } : { resume: 'operator_resumed' },
          }
        : { operation, outcomes: { confirm: 'operator_confirmed' } };
    const attempt = {
      id: 'node-a',
      factory_run_id: run.id,
      flow_run_id: 'flow-a',
      cycle_id: 'cycle-a',
      node_key: node.key,
      node_kind: 'human_gate' as const,
      number: 1,
      input_digest: 'a'.repeat(64),
      execution: { kind: 'built_in' as const },
      started_at: 1,
      deadline: 100,
      retry_of: null,
      retryable: false,
      active: true,
    };
    const requestNodeOperation = vi.fn<FactoryApi['requestNodeOperation']>(async () => ({
      run_id: run.id,
      version: 3,
      state: 'waiting',
      cancellation_requested: false,
      disposition: 'applied',
    }));
    const observeNodeAction = vi.fn<FactoryApi['observeNodeAction']>().mockResolvedValue({
      run_id: run.id,
      node_attempt_id: attempt.id,
      run_version: run.version,
      state: 'waiting',
      description: {
        run_id: run.id,
        node_attempt_id: attempt.id,
        run_version: run.version,
        work_id: run.work_id,
        flow_run_id: attempt.flow_run_id,
        cycle_id: attempt.cycle_id,
        contract: root.reference,
        node_key: node.key,
        input_digest: attempt.input_digest,
        candidate: subject,
        actionable_at: 1,
        deadline: null,
        kind: {
          kind: 'respond',
          binding: node.operator_requests ?? null,
          outcomes: node.outcomes,
          schemas: [],
        },
      },
      accepted_candidate: false,
      recorded_version: null,
      recorded_at: null,
      observed_at: 3,
    });
    const client = createConsoleQueryClient();
    const refresh = vi.fn(async () => {});
    function Commands() {
      const [runError, setRunError] = useState<Error | null>(null);
      return (
        <>
          <button
            onClick={() =>
              setRunError(
                new ManagementApiError({
                  code: 'unavailable',
                  message: 'Run read failed',
                  status: 503,
                  requestId: 'run-read',
                  retryAfterMilliseconds: null,
                }),
              )
            }
          >
            Fail Run refresh
          </button>
          <FactoryRunCommands
            runRead={{
              ...readyRunRead,
              ready: runError === null,
              error: runError,
              refetch: async () => {
                await refresh();
                setRunError(null);
              },
            }}
            api={{ ...factoryApi, requestNodeOperation, observeNodeAction }}
            run={run}
            configuration={configuration}
            attempts={[attempt]}
            flowRuns={[
              { id: 'flow-a', factory_run_id: run.id, definition: root.reference, parent: null },
            ]}
            onRefresh={async () => {}}
          />
        </>
      );
    }
    const router = createMemoryRouter([
      {
        path: '*',
        element: <Commands />,
      },
    ]);
    render(
      <QueryClientProvider client={client}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    await userEvent.type(
      screen.getByRole('textbox', { name: 'Operator reason' }),
      'private operator reason',
    );
    await userEvent.click(screen.getByRole('button', { name: `Review ${operation} request` }));
    const dialog = await screen.findByRole('dialog');
    expect(dialog.textContent).toContain('verified-candidate');
    expect(dialog.textContent).toContain('repository');
    if (selectedOperation === 'abort') {
      const observation = await observeNodeAction.mock.results[0]!.value;
      let finishRead: (value: typeof observation) => void = () => {};
      observeNodeAction.mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            finishRead = resolve;
          }),
      );
      act(() => {
        void client.invalidateQueries({
          queryKey: queryKeys.factoryAction(run.id, attempt.id, {
            projectId: run.project_id,
            issueId: null,
            runVersion: run.version,
          }),
        });
        fireEvent.click(screen.getByText('Fail Run refresh'));
      });
      expect(await within(dialog).findByText('Run read failed')).toBeTruthy();
      expect(
        within(dialog).getByText('Refresh failed. Showing the last loaded Factory Run.'),
      ).toBeTruthy();
      expect(
        within(dialog).getByRole('button', { name: 'Confirm command' }).matches(':disabled'),
      ).toBe(true);
      await userEvent.click(within(dialog).getByRole('button', { name: 'Retry' }));
      expect(refresh).toHaveBeenCalledTimes(1);
      expect(observeNodeAction).toHaveBeenCalledTimes(2);
      await act(async () => finishRead(observation));
      await waitFor(() =>
        expect(
          within(dialog).getByRole('button', { name: 'Confirm command' }).matches(':disabled'),
        ).toBe(false),
      );
    }
    await userEvent.click(within(dialog).getByRole('button', { name: 'Confirm command' }));
    expect(await within(dialog).findByText('Command recorded.')).toBeTruthy();
    expect(requestNodeOperation.mock.calls[0]?.slice(0, 3)).toEqual([
      run.id,
      'node-a',
      {
        operation,
        disposition:
          selectedOperation === 'abort'
            ? 'abort'
            : operation === 'escalation'
              ? 'resume'
              : 'confirm',
        reason: 'private operator reason',
      },
    ]);
    expect(router.state.location.search).toBe('');
    expect(JSON.stringify(localStorage)).not.toContain('private operator reason');
    await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    expect(screen.getByRole('textbox', { name: 'Operator reason' }).matches(':disabled')).toBe(
      true,
    );
    expect(screen.getByText('Command recorded; awaiting execution owner.')).toBeTruthy();
    expect(requestNodeOperation).toHaveBeenCalledTimes(1);
  },
);

it.each([
  { state: 'recorded', hasSummary: true },
  { state: 'waiting', hasSummary: true },
  { state: 'recorded', hasSummary: false },
  { state: 'waiting', hasSummary: true, plainResponse: true, noConfiguration: true },
  { state: 'waiting', hasSummary: true, noConfiguration: true },
  {
    state: 'waiting',
    hasSummary: true,
    plainResponse: true,
    noConfiguration: true,
    outsideJournal: true,
  },
  { state: 'waiting', hasSummary: true, noConfiguration: true, outsideJournal: true },
  {
    state: 'waiting',
    hasSummary: true,
    noConfiguration: true,
    outsideJournal: true,
    directRetry: true,
  },
  {
    state: 'waiting',
    hasSummary: true,
    noConfiguration: true,
    outsideJournal: true,
    summaryTarget: true,
  },
  { state: 'historical', hasSummary: true, noConfiguration: true },
  {
    state: 'historical',
    hasSummary: true,
    noConfiguration: true,
    outsideJournal: true,
    diagnosticLink: true,
  },
  {
    state: 'historical',
    hasSummary: true,
    noConfiguration: true,
    outsideJournal: true,
    summaryTarget: true,
    technicalWait: true,
  },
] as const)(
  'observes a $state action after reopening a Run ($hasSummary, plain response: $plainResponse)',
  async (scenario) => {
    const { state, hasSummary } = scenario;
    const plainResponse = 'plainResponse' in scenario;
    const noConfiguration = 'noConfiguration' in scenario;
    const outsideJournal = 'outsideJournal' in scenario;
    const directRetry = 'directRetry' in scenario;
    const summaryTarget = 'summaryTarget' in scenario;
    const technicalWait = 'technicalWait' in scenario;
    const diagnosticLink = 'diagnosticLink' in scenario;
    if (plainResponse) vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    const run = runFixture();
    if (hasSummary) run.diagnostics.human_actions = [];
    const configuration = configurationFixture();
    const root = configuration.configuration.flow.closure.definitions[0]!;
    const node = root.nodes[0]!;
    node.kind = 'human_gate';
    node.operator_requests = plainResponse
      ? null
      : { operation: 'escalation', outcomes: { abort: 'closed' } };
    const attempt = {
      id: 'node-a',
      factory_run_id: run.id,
      flow_run_id: 'flow-a',
      cycle_id: 'cycle-a',
      node_key: node.key,
      node_kind: 'human_gate' as const,
      number: 1,
      input_digest: 'a'.repeat(64),
      execution: { kind: 'built_in' as const },
      started_at: 1,
      deadline: 100,
      retry_of: null,
      retryable: false,
      active: state !== 'historical',
    };
    if (summaryTarget) {
      run.state = 'waiting';
      run.diagnostics.active_node_count = 1;
      run.diagnostics.current_nodes = [
        {
          id: attempt.id,
          node: attempt.node_key,
          flow_run_id: attempt.flow_run_id,
          cycle_id: attempt.cycle_id,
          attempt: attempt.number,
          node_kind: technicalWait ? 'reasoning' : 'human_gate',
        },
      ];
    }
    const observeNodeAction = vi.fn<FactoryActionsApi['observe']>().mockResolvedValue({
      run_id: run.id,
      node_attempt_id: attempt.id,
      run_version: run.version,
      state,
      description:
        state !== 'waiting'
          ? null
          : {
              run_id: run.id,
              node_attempt_id: attempt.id,
              run_version: run.version,
              work_id: run.work_id,
              flow_run_id: attempt.flow_run_id,
              cycle_id: attempt.cycle_id,
              contract: root.reference,
              node_key: node.key,
              input_digest: attempt.input_digest,
              candidate: null,
              actionable_at: 1,
              deadline: null,
              context: {
                instructions: [],
                review_checks: { public_tests: 'indeterminate' },
                sources: [
                  {
                    record_digest: 'd'.repeat(64),
                    node_attempt_id: 'retained-review',
                    node: 'review',
                  },
                ],
              },
              kind: directRetry
                ? { kind: 'retry' }
                : {
                    kind: 'respond',
                    binding: node.operator_requests,
                    outcomes: node.outcomes,
                    schemas: configuration.configuration.flow.data_schemas,
                  },
            },
      accepted_candidate: false,
      recorded_version: state === 'recorded' ? run.version : null,
      recorded_at: state === 'recorded' ? 2 : null,
      observed_at: 3,
    });
    const requestNodeOperation = vi.fn<FactoryApi['requestNodeOperation']>();
    const retryNode = vi.fn<FactoryApi['retryNode']>().mockResolvedValue({
      run_id: run.id,
      version: 3,
      state: 'waiting',
      cancellation_requested: false,
      disposition: 'applied',
    });
    const router = createMemoryRouter(
      [
        {
          path: '*',
          element: (
            <FactoryRunCommands
              runRead={readyRunRead}
              api={{ ...factoryApi, observeNodeAction, requestNodeOperation, retryNode }}
              run={run}
              configuration={noConfiguration ? undefined : configuration}
              attempts={outsideJournal ? [] : [attempt]}
              flowRuns={
                noConfiguration
                  ? []
                  : [
                      {
                        id: 'flow-a',
                        factory_run_id: run.id,
                        definition: root.reference,
                        parent: null,
                      },
                    ]
              }
              onRefresh={async () => {}}
            />
          ),
        },
      ],
      {
        initialEntries: [
          diagnosticLink
            ? '/factory/run?diagnostic=node-attempts&diagnostic_id=node-a&node_attempt_id=node-a'
            : !summaryTarget && (outsideJournal || state === 'historical')
              ? '/factory/run?node_attempt_id=node-a'
              : '/factory/run',
        ],
      },
    );
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    if (state === 'historical') {
      await act(async () => {});
      expect(observeNodeAction).not.toHaveBeenCalled();
      return;
    }
    await waitFor(() => expect(observeNodeAction).toHaveBeenCalledTimes(1));
    expect(observeNodeAction).toHaveBeenCalledWith(run.id, attempt.id, expect.any(AbortSignal));
    if (directRetry) {
      await userEvent.click(await screen.findByRole('button', { name: 'Request node retry' }));
      await userEvent.click(
        within(await screen.findByRole('dialog')).getByRole('button', { name: 'Confirm command' }),
      );
      expect(await screen.findByText('Command recorded.')).toBeTruthy();
      expect(retryNode).toHaveBeenCalledWith(
        run.id,
        attempt.id,
        expect.objectContaining({ 'If-Match': '"2"' }),
      );
      return;
    }
    await waitFor(() => {
      const control = plainResponse
        ? screen.getByRole('combobox', { name: 'Declared HumanGate outcome' })
        : screen.getByRole('textbox', { name: 'Operator reason' });
      expect(control.matches(':disabled')).toBe(state === 'recorded');
    });
    if (state === 'waiting') {
      expect(screen.getByText('Public tests: could not establish a result')).toBeTruthy();
      expect(
        screen.getByRole('link', { name: /review · Open producing step/ }).getAttribute('href'),
      ).toContain('retained-review');
    }
    expect(requestNodeOperation).not.toHaveBeenCalled();
    if (plainResponse) {
      await act(() => vi.advanceTimersByTimeAsync(3 * OPERATOR_ATTENTION_REFRESH_MILLISECONDS));
      expect(observeNodeAction).toHaveBeenCalledTimes(1);
    }
  },
);

it('keeps paged review materials usable when Run commands are disabled', async () => {
  const configuration = configurationFixture();
  const run = { ...runFixture(), state: 'waiting' as const };
  const issue = {
    project_id: run.project_id,
    issue_id: 'issue-1',
    work_id: run.work_id,
    run_id: run.id,
    request_id: null,
    requirements_version: null,
  };
  run.issue_association = issue;
  run.diagnostics.human_actions = [
    {
      run_id: run.id,
      node_attempt_id: 'review-gate',
      run_version: run.version,
      work_id: run.work_id,
      flow_run_id: 'flow-1',
      cycle_id: 'cycle-1',
      contract: configuration.configuration.flow.closure.root,
      node_key: 'review',
      input_digest: 'a'.repeat(64),
      candidate: null,
      actionable_at: 1,
      deadline: null,
      context: {
        instructions: [],
        review_checks: {},
        sources: [{ record_digest: 'd'.repeat(64), node_attempt_id: 'review-1', node: 'review' }],
      },
      kind: { kind: 'respond', binding: null, outcomes: [], schemas: [] },
    },
  ];
  const page = {
    association: issue,
    run_version: run.version,
    items: [],
    coverage: 'partial' as const,
  };
  mockArtifacts
    .mockResolvedValueOnce({ ...page, next_cursor: 'more' })
    .mockResolvedValueOnce({ ...page, next_cursor: null });
  const router = createMemoryRouter([
    {
      path: '*',
      element: (
        <FactoryRunCommands
          runRead={{ ...readyRunRead, ready: false }}
          api={factoryApi}
          run={run}
          attempts={[]}
          flowRuns={[]}
          onRefresh={async () => {}}
        />
      ),
    },
  ]);
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  expect(screen.getByRole('button', { name: 'Request cancellation' }).matches(':disabled')).toBe(
    true,
  );
  const more = await screen.findByRole('button', { name: 'More materials' });
  await userEvent.click(more);
  expect(mockArtifacts).toHaveBeenLastCalledWith(
    issue.project_id,
    issue.issue_id,
    issue.work_id,
    'more',
    expect.any(AbortSignal),
  );
});

it('distinguishes indexed actions and keeps the remaining action selectable after refresh', async () => {
  const run = runFixture();
  const root = configurationFixture().configuration.flow.closure.definitions[0]!;
  run.state = 'waiting';
  const actions: NonNullable<typeof run.diagnostics.human_actions> = [
    'first_gate',
    'second_gate',
  ].map((node) => ({
    run_id: run.id,
    node_attempt_id: node,
    run_version: run.version,
    work_id: run.work_id,
    flow_run_id: `flow-${node}`,
    cycle_id: `cycle-${node}`,
    contract: root.reference,
    node_key: 'review',
    input_digest: 'a'.repeat(64),
    candidate: null,
    actionable_at: 1,
    deadline: null,
    context: null,
    kind: { kind: 'respond', binding: null, outcomes: [], schemas: [] },
  }));
  run.diagnostics.human_actions = actions;
  const observeNodeAction = vi.fn<FactoryApi['observeNodeAction']>();
  function Commands() {
    const [refreshed, setRefreshed] = useState(false);
    const observedRun = refreshed
      ? {
          ...run,
          version: run.version + 1,
          diagnostics: {
            ...run.diagnostics,
            human_actions: actions
              .slice(0, 1)
              .map((action) => ({ ...action, run_version: run.version + 1 })),
          },
        }
      : run;
    return (
      <>
        <button onClick={() => setRefreshed(true)}>Refresh Run fixture</button>
        <FactoryRunCommands
          runRead={readyRunRead}
          api={{ ...factoryApi, observeNodeAction }}
          run={observedRun}
          attempts={[]}
          flowRuns={[]}
          onRefresh={async () => {}}
        />
      </>
    );
  }
  const router = createMemoryRouter([
    {
      path: '*',
      element: <Commands />,
    },
  ]);
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await userEvent.click(screen.getByRole('combobox', { name: 'Command target node' }));
  await userEvent.click(screen.getByRole('option', { name: /review.*flow-second_gate/ }));
  expect(router.state.location.search).toBe('?node_attempt_id=second_gate');
  expect(observeNodeAction).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole('button', { name: 'Refresh Run fixture' }));
  await userEvent.click(screen.getByRole('combobox', { name: 'Command target node' }));
  await userEvent.click(screen.getByRole('option', { name: /review.*flow-first_gate/ }));
  expect(router.state.location.search).toBe('?node_attempt_id=first_gate');
});

it.each(['operation', 'response'] as const)(
  'shows the frozen candidate for a %s and blocks confirmation after a Run refresh',
  async (kind) => {
    const run = runFixture();
    const root = configurationFixture().configuration.flow.closure.definitions[0]!;
    const candidate = {
      exact: {
        project_id: run.project_id,
        repository_id: 'global-repository',
        base_revision: 'global-base',
      },
      candidate_revision: 'global-candidate',
      changeset_digest: 'a'.repeat(64),
    };
    run.diagnostics.candidate = candidate;
    const schema = configurationFixture().configuration.flow.data_schemas[0]!;
    const observeNodeAction = vi.fn<FactoryActionsApi['observe']>().mockResolvedValue({
      run_id: run.id,
      node_attempt_id: 'specific-action',
      run_version: run.version,
      state: 'waiting',
      description: {
        run_id: run.id,
        node_attempt_id: 'specific-action',
        run_version: run.version,
        work_id: run.work_id,
        flow_run_id: 'flow-a',
        cycle_id: 'cycle-a',
        contract: root.reference,
        node_key: 'specific-action',
        input_digest: 'b'.repeat(64),
        candidate: {
          ...candidate,
          candidate_revision: 'frozen-candidate',
          exact: { ...candidate.exact, base_revision: 'frozen-base' },
        },
        actionable_at: 1,
        deadline: null,
        context: null,
        kind: {
          kind: 'respond',
          binding:
            kind === 'operation'
              ? { operation: 'escalation', outcomes: { abort: 'closed' } }
              : null,
          outcomes: [{ key: 'approved', kind: 'success', schema: schema.reference }],
          schemas: [schema],
        },
      },
      accepted_candidate: false,
      recorded_version: null,
      recorded_at: null,
      observed_at: 3,
    });
    const respondNode = vi.fn<FactoryApi['respondNode']>();
    const requestNodeOperation = vi.fn<FactoryApi['requestNodeOperation']>();
    function Commands() {
      const [version, setVersion] = useState(run.version);
      return (
        <>
          <button onClick={() => setVersion(run.version + 1)}>Receive refreshed Run</button>
          <FactoryRunCommands
            runRead={readyRunRead}
            api={{ ...factoryApi, observeNodeAction, respondNode, requestNodeOperation }}
            run={{ ...run, version }}
            attempts={[]}
            flowRuns={[]}
            onRefresh={async () => {}}
          />
        </>
      );
    }
    const router = createMemoryRouter([{ path: '*', element: <Commands /> }], {
      initialEntries: ['/factory/run?node_attempt_id=specific-action'],
    });
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    if (kind === 'operation') {
      await userEvent.type(
        await screen.findByRole('textbox', { name: 'Operator reason' }),
        'Close run',
      );
      await userEvent.click(screen.getByRole('button', { name: 'Review escalation request' }));
    } else {
      await userEvent.click(await screen.findByRole('checkbox', { name: 'Human response' }));
      await userEvent.click(screen.getByRole('button', { name: 'Review HumanGate response' }));
    }
    const dialog = await screen.findByRole('dialog');
    expect(dialog.textContent).toContain('frozen-candidate');
    expect(dialog.textContent).toContain('frozen-base');
    expect(dialog.textContent).not.toContain('global-candidate');
    const confirm = within(dialog).getByRole('button', { name: 'Confirm command' });
    expect(confirm).toHaveProperty('disabled', false);
    fireEvent.click(screen.getByText('Receive refreshed Run'));
    expect(confirm).toHaveProperty('disabled', true);
    await userEvent.click(confirm);
    expect(respondNode).not.toHaveBeenCalled();
    expect(requestNodeOperation).not.toHaveBeenCalled();
  },
);

it('keeps two available steps selectable after recording a pinned HumanGate response', async () => {
  const run = runFixture();
  const configuration = configurationFixture();
  const root = configuration.configuration.flow.closure.definitions[0]!;
  const node = root.nodes[0]!;
  node.key = 'operator_gate';
  node.kind = 'human_gate';
  node.operator_requests = null;
  node.outcomes = [
    {
      key: 'operator_outcome',
      kind: 'success',
      schema: configuration.configuration.flow.data_schemas[0]!.reference,
    },
  ];
  const otherNode = { ...node, key: 'another_gate' };
  root.nodes.push(otherNode);
  const attempt = {
    id: 'node-a',
    factory_run_id: run.id,
    flow_run_id: 'flow-a',
    cycle_id: 'cycle-a',
    node_key: node.key,
    node_kind: 'human_gate' as const,
    number: 1,
    input_digest: 'a'.repeat(64),
    execution: { kind: 'built_in' as const },
    started_at: 1,
    deadline: 100,
    retry_of: null,
    retryable: false,
    active: true,
    input_summary: {
      accepted_results: [
        { node: 'requirements_policy', outcome: 'review_required', digest: 'b'.repeat(64) },
      ],
      context_sources: [],
      work_task: false,
      work_acceptance: false,
    },
  };
  run.diagnostics.current_nodes = [];
  run.diagnostics.active_node_count = 33;
  const respondNode = vi.fn<FactoryApi['respondNode']>(async () => ({
    run_id: run.id,
    version: 3,
    state: 'waiting',
    cancellation_requested: false,
    disposition: 'applied',
  }));
  function Commands() {
    const [currentRun, setCurrentRun] = useState(run);
    return (
      <FactoryRunCommands
        runRead={readyRunRead}
        api={{
          ...factoryApi,
          respondNode: async (...args) => {
            const result = await respondNode(...args);
            setCurrentRun((current) => ({ ...current, version: result.version }));
            return result;
          },
        }}
        run={currentRun}
        configuration={configuration}
        attempts={[
          { ...attempt, node_key: otherNode.key },
          { ...attempt, id: 'node-selected' },
        ]}
        flowRuns={[
          { id: 'flow-a', factory_run_id: run.id, definition: root.reference, parent: null },
        ]}
        onRefresh={async () => {}}
      />
    );
  }
  const router = createMemoryRouter(
    [
      {
        path: '*',
        element: <Commands />,
      },
    ],
    { initialEntries: ['/factory?node_attempt_id=node-selected'] },
  );
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  expect(screen.getByText('requirements_policy · review_required')).toBeTruthy();
  await userEvent.click(screen.getByRole('checkbox', { name: 'Human response' }));
  await userEvent.click(screen.getByRole('button', { name: 'Review HumanGate response' }));
  const dialog = await screen.findByRole('dialog');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Confirm command' }));
  expect(await within(dialog).findByText('Command recorded.')).toBeTruthy();
  expect(respondNode.mock.calls[0]?.slice(0, 3)).toEqual([
    run.id,
    'node-selected',
    { outcome: 'operator_outcome', value: true },
  ]);
  expect(respondNode.mock.calls[0]?.[3]['If-Match']).toBe('"2"');
  expect(screen.queryByRole('textbox', { name: /JSON/ })).toBeNull();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
  expect(screen.getByRole('checkbox', { name: 'Human response' }).matches(':disabled')).toBe(true);
  const selectStep = async (name: string) => {
    const selector = screen.getByRole('combobox', { name: 'Command target node' });
    expect(selector.matches(':disabled')).toBe(false);
    await userEvent.click(selector);
    await userEvent.click(screen.getByRole('option', { name }));
  };
  await selectStep('another_gate · 1 · cycle-a');
  expect(screen.getByRole('checkbox', { name: 'Human response' }).matches(':disabled')).toBe(false);
  await userEvent.click(screen.getByRole('checkbox', { name: 'Human response' }));
  await userEvent.click(screen.getByRole('button', { name: 'Review HumanGate response' }));
  respondNode.mockResolvedValueOnce({
    run_id: run.id,
    version: 4,
    state: 'waiting',
    cancellation_requested: false,
    disposition: 'applied',
  });
  const secondDialog = await screen.findByRole('dialog');
  await userEvent.click(within(secondDialog).getByRole('button', { name: 'Confirm command' }));
  expect(await within(secondDialog).findByText('Command recorded.')).toBeTruthy();
  expect(respondNode).toHaveBeenCalledTimes(2);
  expect(respondNode.mock.calls[1]?.slice(0, 3)).toEqual([
    run.id,
    'node-a',
    { outcome: 'operator_outcome', value: true },
  ]);
  expect(respondNode.mock.calls[1]?.[3]['If-Match']).toBe('"3"');
  await userEvent.click(within(secondDialog).getByRole('button', { name: 'Close' }));
  await selectStep('operator_gate · 1 · cycle-a');
  expect(screen.getByRole('checkbox', { name: 'Human response' }).matches(':disabled')).toBe(true);
  expect(respondNode).toHaveBeenCalledTimes(2);
});
it('replays one frozen cancellation intent after a lost response with the original strong precondition', async () => {
  const run = runFixture();
  const failure = new ManagementApiError({
    code: 'transport_failure',
    message: 'safe transport failure',
    status: null,
    requestId: null,
    retryAfterMilliseconds: null,
  });
  const cancelRun = vi
    .fn<FactoryApi['cancelRun']>()
    .mockRejectedValueOnce(failure)
    .mockResolvedValue({
      run_id: run.id,
      version: 3,
      state: 'waiting',
      cancellation_requested: true,
      disposition: 'replayed',
    });
  const queryClient = createConsoleQueryClient();
  const invalidate = vi.spyOn(queryClient, 'invalidateQueries');
  const router = createMemoryRouter([
    {
      path: '*',
      element: (
        <FactoryRunCommands
          runRead={readyRunRead}
          api={{ ...factoryApi, cancelRun }}
          run={run}
          configuration={configurationFixture()}
          attempts={[]}
          flowRuns={[]}
          onRefresh={async () => {}}
        />
      ),
    },
  ]);
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await userEvent.click(screen.getByRole('button', { name: 'Request cancellation' }));
  const dialog = await screen.findByRole('dialog');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Confirm command' }));
  await userEvent.click(await within(dialog).findByRole('button', { name: 'Retry same command' }));
  expect(await within(dialog).findByText('Cancellation requested.')).toBeTruthy();
  expect(
    within(dialog).getByRole('link', { name: 'View audit evidence' }).getAttribute('href'),
  ).toBe(`/factory/${run.id}?diagnostic=audit`);
  expect(cancelRun).toHaveBeenCalledTimes(2);
  expect(cancelRun.mock.calls[0]).toEqual(cancelRun.mock.calls[1]);
  expect(cancelRun.mock.calls[0]?.[1]).toMatchObject({
    'If-Match': '"2"',
    'Idempotency-Key': expect.any(String),
  });
  expect(invalidate.mock.calls.map(([target]) => target?.queryKey)).toContainEqual([
    'factory',
    'run',
    run.id,
  ]);
  expect(router.state.location.search).not.toContain('safe transport');
});

it('does not offer delivery for a candidate accepted by a different exact Decision subject', async () => {
  const run = runFixture();
  const configuration = configurationFixture();
  const root = configuration.configuration.flow.closure.definitions[0]!;
  const node = root.nodes[0]!;
  node.kind = 'human_gate';
  node.operator_requests = { operation: 'delivery', outcomes: { confirm: 'operator_confirmed' } };
  const subject = {
    exact: {
      project_id: run.project_id,
      repository_id: 'repository',
      base_revision: 'revision-a',
    },
    candidate_revision: 'accepted-a',
    changeset_digest: 'a'.repeat(64),
  };
  run.diagnostics.latest_decision = { id: 'decision', outcome: 'accept', subject };
  run.diagnostics.candidate = { ...subject, candidate_revision: 'unaccepted-b' };
  const attempt = {
    id: 'node-a',
    factory_run_id: run.id,
    flow_run_id: 'flow-a',
    cycle_id: 'cycle-a',
    node_key: node.key,
    node_kind: 'human_gate' as const,
    number: 1,
    input_digest: 'a'.repeat(64),
    execution: { kind: 'built_in' as const },
    started_at: 1,
    deadline: 100,
    retry_of: null,
    retryable: false,
    active: true,
  };
  const router = createMemoryRouter([
    {
      path: '*',
      element: (
        <FactoryRunCommands
          runRead={readyRunRead}
          api={factoryApi}
          run={run}
          configuration={configuration}
          attempts={[attempt]}
          flowRuns={[
            { id: 'flow-a', factory_run_id: run.id, definition: root.reference, parent: null },
          ]}
          onRefresh={async () => {}}
        />
      ),
    },
  ]);
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await userEvent.type(
    screen.getByRole('textbox', { name: 'Operator reason' }),
    'Synthetic reason',
  );
  expect(
    (screen.getByRole('button', { name: 'Review delivery request' }) as HTMLButtonElement).disabled,
  ).toBe(true);
});

it('confirms one exact pending profile intent, prevents duplicate choice and distinguishes the recorded command from execution', async () => {
  const { pendingProfileFixture } = await import('../../../tests/fixtures/factoryRoles');
  const selection = pendingProfileFixture();
  selection.selector_error = 'unavailable';
  const run = runFixture();
  const selectProfile = vi.fn(async () => ({
    run_id: run.id,
    version: 3,
    state: 'waiting' as const,
    cancellation_requested: false,
    disposition: 'applied' as const,
  }));
  const router = createMemoryRouter([
    {
      path: '*',
      element: (
        <FactoryRunCommands
          runRead={readyRunRead}
          api={{ ...factoryApi, selectProfile }}
          run={run}
          attempts={[]}
          flowRuns={[]}
          profileSelections={[selection]}
          onRefresh={vi.fn()}
        />
      ),
    },
  ]);
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  expect(await screen.findByText('unavailable')).toBeTruthy();
  const open = await screen.findByRole('button', { name: 'Review profile choice' });
  await userEvent.click(open);
  expect(selectProfile).not.toHaveBeenCalled();
  const dialog = await screen.findByRole('dialog');
  expect(within(dialog).getByText(new RegExp(selection.input_digest))).toBeTruthy();
  await userEvent.dblClick(within(dialog).getByRole('button', { name: 'Confirm command' }));
  await within(dialog).findByText('Command recorded.');
  expect(selectProfile).toHaveBeenCalledTimes(1);
  expect(selectProfile).toHaveBeenCalledWith(
    run.id,
    selection.input_digest,
    { profile: selection.eligible_candidates[0]!.profile },
    { 'If-Match': '"2"', 'Idempotency-Key': expect.any(String) },
  );
  expect(screen.queryByText('Execution started.')).toBeNull();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
  expect(screen.queryByRole('button', { name: 'Review profile choice' })).toBeNull();
});
it.each(['expired', 'cancelled', 'superseded', 'accepted', 'committed'] as const)(
  'does not offer a profile choice for %s input',
  async (kind) => {
    const { pendingProfileFixture } = await import('../../../tests/fixtures/factoryRoles');
    const selection = pendingProfileFixture();
    const run = runFixture();
    if (kind === 'expired') selection.deadline = 1;
    if (kind === 'cancelled') run.state = 'cancelled';
    if (kind === 'superseded') selection.superseded = true;
    if (kind === 'accepted')
      selection.pending_control = {
        id: '4'.repeat(64),
        profile: selection.eligible_candidates[0]!.profile,
        version: 3,
        recorded_at: 2,
      };
    if (kind === 'committed') selection.profile = selection.eligible_candidates[0]!.profile;
    const router = createMemoryRouter([
      {
        path: '*',
        element: (
          <FactoryRunCommands
            runRead={readyRunRead}
            api={factoryApi}
            run={run}
            attempts={[]}
            flowRuns={[]}
            profileSelections={[selection]}
            onRefresh={vi.fn()}
          />
        ),
      },
    ]);
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    expect(screen.queryByRole('button', { name: 'Review profile choice' })).toBeNull();
  },
);

it('expires an open profile confirmation at its original deadline before sending a new command', async () => {
  const { pendingProfileFixture } = await import('../../../tests/fixtures/factoryRoles');
  vi.useFakeTimers();
  try {
    const selection = pendingProfileFixture();
    selection.deadline = Date.now() + 1_000;
    const selectProfile = vi.fn();
    const run = runFixture();
    const router = createMemoryRouter([
      {
        path: '*',
        element: (
          <FactoryRunCommands
            runRead={readyRunRead}
            api={{ ...factoryApi, selectProfile }}
            run={run}
            attempts={[]}
            flowRuns={[]}
            profileSelections={[selection]}
            onRefresh={vi.fn()}
          />
        ),
      },
    ]);
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Review profile choice' }));
    await act(async () => {
      vi.advanceTimersByTime(1_000);
    });
    expect(
      within(screen.getByRole('dialog')).getByRole('button', { name: 'Confirm command' }),
    ).toHaveProperty('disabled', true);
    expect(selectProfile).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});
