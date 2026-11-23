// @vitest-environment jsdom
import { QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import { createConsoleQueryClient, queryKeys } from '../../app/query';
import { PresentationProvider } from '../../app/presentation/PresentationProvider';
import { FactoryLandingView, FactoryRunView } from './FactoryViews';
import { factoryApi } from './api';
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

it('retains a Run but marks it stale when its authoritative refresh fails', async () => {
  const run = runFixture();
  const failure = new ManagementApiError({
    code: 'unavailable',
    message: 'safe run refresh failure',
    requestId: 'run-refresh',
    retryAfterMilliseconds: null,
    status: 503,
  });
  const api = {
    ...factoryApi,
    getRun: vi.fn().mockResolvedValueOnce(run).mockRejectedValue(failure),
    getConfiguration: vi.fn(async () => configurationFixture()),
    listDiagnostics: vi.fn(async () => ({ items: [], next_cursor: null })),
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
  await client.invalidateQueries({ queryKey: queryKeys.factoryRun(run.id) });
  expect(await screen.findByText('safe run refresh failure')).toBeTruthy();
  expect(screen.getByRole('heading', { name: run.external_identity })).toBeTruthy();
});

it('refreshes an active Run and its journal through termination, then stops polling', async () => {
  vi.useFakeTimers();
  const run = runFixture();
  let stopped = false;
  const api = {
    ...factoryApi,
    getRun: vi.fn(async () =>
      stopped ? { ...run, state: 'stopped' as const, version: run.version + 1 } : run,
    ),
    getConfiguration: vi.fn(async () => configurationFixture()),
    listDiagnostics: vi.fn(async (_id: string, collection: string) => ({
      next_cursor: null,
      items:
        stopped && collection === 'node-attempts'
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
  stopped = true;
  await act(() => vi.advanceTimersByTimeAsync(10000));
  expect(
    within(screen.getByRole('region', { name: 'Run overview' })).getByText(/^Execution stopped/u),
  ).toBeTruthy();
  expect(screen.getAllByRole('row', { name: /completed_stage/ }).length).toBeGreaterThan(0);
  const reads = api.getRun.mock.calls.length;
  await act(() => vi.advanceTimersByTimeAsync(15000));
  expect(api.getRun.mock.calls.length).toBe(reads);
});
