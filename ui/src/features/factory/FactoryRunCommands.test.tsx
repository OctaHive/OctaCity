// @vitest-environment jsdom
import { useState } from 'react';
import { QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, within, fireEvent, act, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import { ManagementApiError } from '../../api/client';
import { createConsoleQueryClient } from '../../app/query';
import { configurationFixture, runFixture } from '../../../tests/fixtures/factory';
import { factoryApi, type FactoryApi } from './api';
import { FactoryRunCommands } from './FactoryRunCommands';
import type { FactoryActionsApi } from '../../api/factoryActions';

afterEach(cleanup);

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
    const router = createMemoryRouter([
      {
        path: '*',
        element: (
          <FactoryRunCommands
            api={{ ...factoryApi, requestNodeOperation, observeNodeAction }}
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
      'private operator reason',
    );
    await userEvent.click(screen.getByRole('button', { name: `Review ${operation} request` }));
    const dialog = await screen.findByRole('dialog');
    expect(dialog.textContent).toContain('verified-candidate');
    expect(dialog.textContent).toContain('repository');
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
] as const)(
  'observes a $state close action after reopening a Run (human action summary: $hasSummary)',
  async ({ state, hasSummary }) => {
    const run = runFixture();
    if (hasSummary) run.diagnostics.human_actions = [];
    const configuration = configurationFixture();
    const root = configuration.configuration.flow.closure.definitions[0]!;
    const node = root.nodes[0]!;
    node.kind = 'human_gate';
    node.operator_requests = { operation: 'escalation', outcomes: { abort: 'closed' } };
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
    const observeNodeAction = vi.fn<FactoryActionsApi['observe']>().mockResolvedValue({
      run_id: run.id,
      node_attempt_id: attempt.id,
      run_version: run.version,
      state,
      description:
        state === 'recorded'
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
              kind: {
                kind: 'respond',
                binding: node.operator_requests,
                outcomes: node.outcomes,
                schemas: [],
              },
            },
      accepted_candidate: false,
      recorded_version: state === 'recorded' ? run.version : null,
      recorded_at: state === 'recorded' ? 2 : null,
      observed_at: 3,
    });
    const requestNodeOperation = vi.fn<FactoryApi['requestNodeOperation']>();
    const router = createMemoryRouter([
      {
        path: '*',
        element: (
          <FactoryRunCommands
            api={{ ...factoryApi, observeNodeAction, requestNodeOperation }}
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
    await waitFor(() => expect(observeNodeAction).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(screen.getByRole('textbox', { name: 'Operator reason' }).matches(':disabled')).toBe(
        state === 'recorded',
      ),
    );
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
