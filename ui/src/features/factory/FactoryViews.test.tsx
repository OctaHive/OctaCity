// @vitest-environment jsdom
import { onlineManager, QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import {
  createConsoleQueryClient,
  OPERATOR_ATTENTION_REFRESH_MILLISECONDS,
  queryKeys,
} from '../../app/query';
import { PresentationProvider } from '../../app/presentation/PresentationProvider';
import { FactoryLandingView, FactoryRunView } from './FactoryViews';
import { factoryApi, type FactoryApi } from './api';
import { ManagementApiError } from '../../api/client';
import {
  configurationFixture,
  diagnosticFixture,
  runFixture,
} from '../../../tests/fixtures/factory';
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it('shows the completed Run outcome in the Run list', async () => {
  const run = runFixture();
  run.state = 'completed';
  run.diagnostics.completion = {
    terminal: 'blocked-end',
    node_attempt_id: 'attempt',
    node: 'check',
    outcome: 'blocked',
    kind: 'failure',
    command_status: 'environment_unavailable',
  };
  const api = {
    ...factoryApi,
    listRuns: vi.fn(async () => ({ items: [run], total: 1, next_cursor: null })),
  };
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider
        router={createMemoryRouter([{ path: '*', element: <FactoryLandingView api={api} /> }])}
      />
    </QueryClientProvider>,
  );
  expect(await screen.findByText('· blocked')).toBeTruthy();
  expect(screen.queryByText('· completed')).toBeNull();
});

it('keeps Run cancellation usable when provider-scoped diagnostics are unavailable', async () => {
  const run = runFixture();
  const failure = new ManagementApiError({
    code: 'unavailable',
    message: 'safe provider unavailable',
    requestId: 'diagnostic-request',
    retryAfterMilliseconds: null,
    status: 503,
  });
  const api = {
    ...factoryApi,
    getRun: vi.fn(async () => run),
    getConfiguration: vi.fn(async () => {
      throw failure;
    }),
    listDiagnostics: vi.fn(async () => {
      throw failure;
    }),
  };
  const router = createMemoryRouter(
    [{ path: '/factory/:factoryRunId', element: <FactoryRunView api={api} /> }],
    { initialEntries: [`/factory/${run.id}`] },
  );
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Request cancellation' }));
  expect(await screen.findByRole('dialog', { name: 'Confirm Run command?' })).toBeTruthy();
  expect(screen.getAllByText('safe provider unavailable').length).toBeGreaterThan(0);
});
it('opens the selected Project workbench from a copied link and exposes visible configuration versions', async () => {
  const configuration = configurationFixture();
  const projectId = configuration.configuration.reference.project_id;
  const api = {
    ...factoryApi,
    listRuns: vi.fn(async () => ({ items: [], total: 0, next_cursor: null })),
    listConfigurations: vi.fn(async () => ({
      items: [
        {
          ...configuration.configuration.reference,
          enabled: true,
          created_at_unix_ms: 1,
          published_at_unix_ms: 1,
        },
      ],
      total: 1,
      next_cursor: null,
    })),
    getConfiguration: vi.fn(async () => configuration),
    listFlows: vi.fn(async () => ({ items: [], total: 0, next_cursor: null })),
  };
  const router = createMemoryRouter([{ path: '*', element: <FactoryLandingView api={api} /> }], {
    initialEntries: [`/factory?project_id=${projectId}&state=waiting`],
  });
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await userEvent.click(
    await screen.findByRole('button', { name: 'Inspect Factory Configuration · v1' }),
  );
  expect(await screen.findByText('manual.medium · v1')).toBeTruthy();
  expect(api.listRuns).toHaveBeenCalledWith(
    projectId,
    { state: 'waiting' },
    null,
    expect.any(AbortSignal),
  );
});
it('favorites an exact Run identity without persisting its task or displayed diagnostics', async () => {
  const run = runFixture();
  const api = { ...factoryApi, getRun: vi.fn(async () => run) };
  let stored = '';
  const storage = {
    getItem: () => null,
    setItem: (_key: string, value: string) => {
      stored = value;
    },
  };
  const router = createMemoryRouter(
    [{ path: '/factory/:factoryRunId', element: <FactoryRunView api={api} /> }],
    { initialEntries: [`/factory/${run.id}?state=waiting&source=manual`] },
  );
  render(
    <PresentationProvider storage={storage}>
      <QueryClientProvider client={createConsoleQueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>
    </PresentationProvider>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Add to Favorites' }));
  expect(JSON.parse(stored).favorites).toEqual([{ kind: 'factory_run', id: run.id }]);
  expect(stored).not.toContain(run.external_identity);
  const ownerLink = screen.getByRole('link', { name: 'Open Project Factory workbench' });
  const ownerUrl = new URL(ownerLink.getAttribute('href') ?? '', 'http://localhost');
  expect(ownerUrl.searchParams.get('state')).toBe('waiting');
  expect(ownerUrl.searchParams.get('source')).toBe('manual');
  expect(screen.getByRole('button', { name: 'Remove from Favorites' })).toBeTruthy();
});

it('retains a stopped Run but blocks a new command while its refresh is pending or failed', async () => {
  const run = runFixture();
  run.state = 'stopped';
  let rejectRefresh!: (reason: Error) => void;
  const pending = new Promise<never>((_, reject) => {
    rejectRefresh = reject;
  });
  const failure = new ManagementApiError({
    code: 'unavailable',
    message: 'safe run refresh failure',
    requestId: 'run-refresh',
    retryAfterMilliseconds: null,
    status: 503,
  });
  const api = {
    ...factoryApi,
    getRun: vi.fn().mockResolvedValueOnce(run).mockReturnValueOnce(pending).mockResolvedValue(run),
    getConfiguration: vi.fn(async () => configurationFixture()),
    listDiagnostics: vi.fn(async () => ({ items: [], next_cursor: null })),
    cancelRun: vi.fn<FactoryApi['cancelRun']>(),
  };
  const client = createConsoleQueryClient();
  const router = createMemoryRouter(
    [{ path: '/factory/:factoryRunId', element: <FactoryRunView api={api} /> }],
    { initialEntries: [`/factory/${run.id}`] },
  );
  render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await screen.findByRole('heading', { name: run.external_identity });
  await userEvent.click(screen.getByRole('button', { name: 'Request cancellation' }));
  const confirm = within(screen.getByRole('dialog')).getByRole('button', {
    name: 'Confirm command',
  });
  expect(confirm).toHaveProperty('disabled', false);
  const refresh = client.invalidateQueries({ queryKey: queryKeys.factoryRun(run.id) });
  await waitFor(() => expect(confirm).toHaveProperty('disabled', true));
  rejectRefresh(failure);
  await refresh;
  const dialog = within(screen.getByRole('dialog'));
  expect(await dialog.findByText('safe run refresh failure')).toBeTruthy();
  expect(screen.getByRole('heading', { name: run.external_identity })).toBeTruthy();
  expect(confirm).toHaveProperty('disabled', true);
  await userEvent.click(confirm);
  expect(api.cancelRun).not.toHaveBeenCalled();
  await userEvent.click(dialog.getByRole('button', { name: 'Retry' }));
  await waitFor(() => expect(confirm).toHaveProperty('disabled', false));
});

it('retains the selected action materials and blocks confirmation until its exact read recovers', async () => {
  const run = { ...runFixture(), state: 'waiting' as const };
  const configuration = configurationFixture();
  const id = 'missing-index-gate';
  run.diagnostics.human_actions = [];
  run.diagnostics.current_nodes = [
    {
      id,
      node: 'review',
      flow_run_id: 'flow',
      cycle_id: 'cycle',
      attempt: 1,
      node_kind: 'human_gate',
    },
  ];
  const observed = {
    run_id: run.id,
    node_attempt_id: id,
    run_version: run.version,
    state: 'waiting',
    description: {
      run_id: run.id,
      node_attempt_id: id,
      node_key: 'review',
      run_version: run.version,
      work_id: run.work_id,
      flow_run_id: 'flow',
      cycle_id: 'cycle',
      contract: configuration.configuration.flow.closure.root,
      candidate: null,
      input_digest: 'a'.repeat(64),
      actionable_at: 1,
      deadline: null,
      kind: {
        kind: 'respond',
        binding: { operation: 'escalation', outcomes: { abort: 'closed' } },
        outcomes: [],
        schemas: [],
      },
      context: { instructions: ['Retained review material'], review_checks: {}, sources: [] },
    },
    accepted_candidate: false,
    recorded_at: null,
    recorded_version: null,
    observed_at: 3,
  } satisfies Awaited<ReturnType<FactoryApi['observeNodeAction']>>;
  const observedError = new ManagementApiError({
    code: 'unavailable',
    message: 'Exact action refresh failed',
    status: 503,
    requestId: 'action-refresh',
    retryAfterMilliseconds: null,
  });
  let rejectRefresh!: (reason: Error) => void;
  const pending = new Promise<never>((_, reject) => {
    rejectRefresh = reject;
  });
  const api = {
    ...factoryApi,
    getRun: vi.fn(async () => run),
    getConfiguration: vi.fn(async () => configuration),
    listDiagnostics: vi.fn(async () => ({ items: [], next_cursor: null })),
    observeNodeAction: vi
      .fn<FactoryApi['observeNodeAction']>()
      .mockResolvedValueOnce(observed)
      .mockReturnValueOnce(pending)
      .mockResolvedValue(observed),
    requestNodeOperation: vi.fn<FactoryApi['requestNodeOperation']>(),
  };
  const client = createConsoleQueryClient();
  const router = createMemoryRouter(
    [{ path: '/factory/:factoryRunId', element: <FactoryRunView api={api} /> }],
    { initialEntries: [`/factory/${run.id}`] },
  );
  render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await screen.findByText('Retained review material');
  await userEvent.type(
    screen.getByRole('textbox', { name: 'Operator reason' }),
    'Close after review',
  );
  await userEvent.click(screen.getByRole('button', { name: 'Review escalation request' }));
  const dialog = within(screen.getByRole('dialog'));
  const confirm = dialog.getByRole('button', { name: 'Confirm command' });
  const key = queryKeys.factoryAction(run.id, id);
  let refresh!: Promise<void>;
  act(() => {
    refresh = client.invalidateQueries({ queryKey: key });
    confirm.click();
  });
  expect(api.requestNodeOperation).not.toHaveBeenCalled();
  await waitFor(() => expect(confirm).toHaveProperty('disabled', true));
  rejectRefresh(observedError);
  await refresh;
  expect(await dialog.findByText('Exact action refresh failed')).toBeTruthy();
  expect(screen.getByText('Retained review material')).toBeTruthy();
  expect(confirm).toHaveProperty('disabled', true);
  await userEvent.click(dialog.getByRole('button', { name: 'Retry' }));
  await waitFor(() => expect(confirm).toHaveProperty('disabled', false));
  expect(api.observeNodeAction).toHaveBeenCalledTimes(3);
  expect(api.requestNodeOperation).not.toHaveBeenCalled();
});

it.each(['paused', 'fetching'] as const)(
  'blocks an unsent Run command when its refresh is %s',
  async (fetchStatus) => {
    const run = { ...runFixture(), state: 'stopped' as const };
    const api = {
      ...factoryApi,
      getRun: vi
        .fn()
        .mockResolvedValueOnce(run)
        .mockReturnValue(new Promise(() => {})),
      getConfiguration: vi.fn(async () => configurationFixture()),
      listDiagnostics: vi.fn(async () => ({ items: [], next_cursor: null })),
      cancelRun: vi.fn<FactoryApi['cancelRun']>(),
    };
    const client = createConsoleQueryClient();
    const router = createMemoryRouter(
      [{ path: '/factory/:factoryRunId', element: <FactoryRunView api={api} /> }],
      {
        initialEntries: [`/factory/${run.id}`],
      },
    );
    render(
      <QueryClientProvider client={client}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    await screen.findByRole('heading', { name: run.external_identity });
    await userEvent.click(screen.getByRole('button', { name: 'Request cancellation' }));
    const confirm = within(screen.getByRole('dialog')).getByRole('button', {
      name: 'Confirm command',
    });
    expect(confirm).toHaveProperty('disabled', false);
    try {
      act(() => {
        onlineManager.setOnline(fetchStatus !== 'paused');
        void client.invalidateQueries({ queryKey: queryKeys.factoryRun(run.id) });
        expect(client.getQueryState(queryKeys.factoryRun(run.id))?.fetchStatus).toBe(fetchStatus);
        // A click can reach the old dialog before the query observer redraws it.
        confirm.click();
      });
      expect(api.cancelRun).not.toHaveBeenCalled();
      await waitFor(() => expect(confirm).toHaveProperty('disabled', true));
      if (fetchStatus === 'paused') {
        expect(
          within(screen.getByRole('dialog')).getByText(/Waiting for a network connection/),
        ).toBeTruthy();
      }
    } finally {
      onlineManager.setOnline(true);
    }
  },
);

it.each([false, true])(
  'retries only the failed Run read from confirmation (offline: %s)',
  async (offline) => {
    const run = { ...runFixture(), state: 'stopped' as const };
    let finishRetry: (result: typeof run) => void = () => {};
    const retry = new Promise<typeof run>((resolve) => {
      finishRetry = resolve;
    });
    const api = {
      ...factoryApi,
      getRun: vi
        .fn<FactoryApi['getRun']>()
        .mockResolvedValueOnce(run)
        .mockRejectedValueOnce(
          new ManagementApiError({
            code: 'unavailable',
            status: 503,
            message: 'Run refresh failed',
            requestId: 'run-read',
            retryAfterMilliseconds: null,
          }),
        )
        .mockReturnValueOnce(retry)
        .mockResolvedValue(run),
      getConfiguration: vi.fn(async () => configurationFixture()),
      listDiagnostics: vi.fn(async () => ({ items: [], next_cursor: null })),
      cancelRun: vi.fn<FactoryApi['cancelRun']>(),
    };
    const client = createConsoleQueryClient();
    const router = createMemoryRouter(
      [{ path: '/factory/:factoryRunId', element: <FactoryRunView api={api} /> }],
      { initialEntries: [`/factory/${run.id}`] },
    );
    render(
      <QueryClientProvider client={client}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    await userEvent.click(await screen.findByRole('button', { name: 'Request cancellation' }));
    const dialog = within(screen.getByRole('dialog'));
    await client.invalidateQueries({ queryKey: queryKeys.factoryRun(run.id) });
    await dialog.findByText('Run refresh failed');
    const beforeRetry = api.listDiagnostics.mock.calls.length;
    expect(beforeRetry).toBeGreaterThan(0);
    try {
      if (offline) onlineManager.setOnline(false);
      const retryButton = dialog.getByRole('button', { name: 'Retry' });
      if (offline) await userEvent.click(retryButton);
      else {
        // Both clicks can arrive before the query observer redraws the dialog.
        act(() => {
          retryButton.click();
          retryButton.click();
        });
        expect(api.getRun).toHaveBeenCalledTimes(3);
      }
      if (offline) {
        expect(await dialog.findByText(/Waiting for a network connection/)).toBeTruthy();
        expect(dialog.queryByRole('button', { name: 'Retry' })).toBeNull();
        expect(dialog.getByRole('button', { name: 'Confirm command' })).toHaveProperty(
          'disabled',
          true,
        );
        expect(api.getRun).toHaveBeenCalledTimes(2);
        onlineManager.setOnline(true);
      }
      await waitFor(() => expect(api.getRun).toHaveBeenCalledTimes(3));
      expect(
        await dialog.findByText('Refreshing Factory Run. Previously loaded data remains visible.'),
      ).toBeTruthy();
      expect(dialog.queryByRole('button', { name: 'Retry' })).toBeNull();
      await act(async () => finishRetry(run));
      await waitFor(() =>
        expect(dialog.getByRole('button', { name: 'Confirm command' })).toHaveProperty(
          'disabled',
          false,
        ),
      );
      expect(api.getRun).toHaveBeenCalledTimes(3);
      // Reconnecting may independently refresh stale journal queries.
      if (!offline) expect(api.listDiagnostics).toHaveBeenCalledTimes(beforeRetry);
      expect(api.cancelRun).not.toHaveBeenCalled();
    } finally {
      onlineManager.setOnline(true);
    }
  },
);

it('refreshes a stopped Run with an open confirmation and blocks the old command', async () => {
  vi.useFakeTimers();
  const run = runFixture();
  run.state = 'stopped';
  const api = {
    ...factoryApi,
    getRun: vi
      .fn()
      .mockResolvedValueOnce(run)
      .mockResolvedValue({ ...run, version: run.version + 1 }),
    getConfiguration: vi.fn(async () => configurationFixture()),
    listDiagnostics: vi.fn(async () => ({ items: [], next_cursor: null })),
    cancelRun: vi.fn<FactoryApi['cancelRun']>(),
  };
  const router = createMemoryRouter(
    [{ path: '/factory/:factoryRunId', element: <FactoryRunView api={api} /> }],
    { initialEntries: [`/factory/${run.id}`] },
  );
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await act(() => vi.advanceTimersByTimeAsync(100));
  act(() => screen.getByRole('button', { name: 'Request cancellation' }).click());
  const confirm = within(screen.getByRole('dialog')).getByRole('button', {
    name: 'Confirm command',
  });
  expect(confirm).toHaveProperty('disabled', false);
  await act(() => vi.advanceTimersByTimeAsync(OPERATOR_ATTENTION_REFRESH_MILLISECONDS));
  expect(confirm).toHaveProperty('disabled', true);
  expect(
    within(screen.getByRole('dialog')).getByText(/The Run changed. Close this confirmation/),
  ).toBeTruthy();
  act(() => confirm.click());
  expect(api.cancelRun).not.toHaveBeenCalled();
});

it('refreshes an active Run and its journal through termination, then stops polling', async () => {
  vi.useFakeTimers();
  const run = runFixture();
  let cancelled = false;
  const api = {
    ...factoryApi,
    getRun: vi.fn(async () =>
      cancelled ? { ...run, state: 'cancelled' as const, version: run.version + 1 } : run,
    ),
    getConfiguration: vi.fn(async () => configurationFixture()),
    listDiagnostics: vi.fn(async (_id: string, collection: string) => ({
      next_cursor: null,
      items:
        cancelled && collection === 'node-attempts'
          ? diagnosticFixture('node-attempts').map((item) =>
              item.kind === 'node_attempt'
                ? {
                    ...item,
                    record: { ...item.record, node_key: 'completed_stage', active: false },
                  }
                : item,
            )
          : [],
    })),
  };
  const router = createMemoryRouter(
    [{ path: '/factory/:factoryRunId', element: <FactoryRunView api={api} /> }],
    { initialEntries: [`/factory/${run.id}`] },
  );
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await act(() => vi.advanceTimersByTimeAsync(100));
  cancelled = true;
  await act(() => vi.advanceTimersByTimeAsync(10000));
  expect(
    within(screen.getByRole('region', { name: 'Run overview' })).getByText(/^cancelled · v/u),
  ).toBeTruthy();
  expect(screen.getAllByRole('row', { name: /completed_stage/ }).length).toBeGreaterThan(0);
  const reads = api.getRun.mock.calls.length;
  await act(() => vi.advanceTimersByTimeAsync(15000));
  expect(api.getRun.mock.calls.length).toBe(reads);
});
