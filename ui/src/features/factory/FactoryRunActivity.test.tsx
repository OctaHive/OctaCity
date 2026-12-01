// @vitest-environment jsdom
import type { JobEventSource } from '../../api/jobEvents';
import { QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, expect, it, vi } from 'vitest';
import { createConsoleQueryClient } from '../../app/query';
import { readyRunRead, configurationFixture, runFixture } from '../../../tests/fixtures/factory';
import { factoryApi, type FactoryApi } from './api';
import { FactoryRunDiagnostics } from './FactoryRunDiagnostics';

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it('replays retained agent messages with the last nonempty line as status, excluding tool stdout and heartbeats', async () => {
  const run = runFixture();
  const message = (sequence: number, text: string) => ({
    sequence,
    kind: 'runner',
    occurred_at_unix_ms: sequence * 1000,
    payload: {
      source: 'runner',
      event: {
        schema_version: 4,
        category: 'execution',
        sequence,
        data: {
          type: 'progress',
          progress: { message_id: String(sequence).repeat(64), message: text },
        },
      },
    },
  });
  const getJobEvents = vi.fn<JobEventSource['getJobEvents']>(async () => ({
    cursor: 4,
    items: [
      message(1, 'Inspecting the project'),
      {
        sequence: 2,
        kind: 'runner',
        occurred_at_unix_ms: 2000,
        payload: {
          source: 'runner',
          event: {
            category: 'execution',
            data: {
              type: 'output',
              stream: 'stdout',
              payload: { format: 'line', data: 'private-tool-output' },
            },
          },
        },
      },
      message(3, 'Prepared the tests\nWaiting for test discovery\n'),
      {
        sequence: 4,
        kind: 'agent',
        occurred_at_unix_ms: 4000,
        payload: {
          source: 'agent',
          event: { type: 'resource_usage', usage: { elapsed_ms: 4000 } },
        },
      },
    ],
  }));
  const api = {
    ...factoryApi,
    getConfiguration: vi.fn(async () => configurationFixture()),
    getJob: vi.fn(async () => ({
      id: 'job-a',
      state: 'succeeded' as const,
      event_cursor: 4,
      terminal: null,
    })),
    getJobEvents,
    listDiagnostics: vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection) => ({
      next_cursor: null,
      items:
        collection === 'builds'
          ? [
              {
                kind: 'build',
                record: {
                  id: 'execution-a',
                  node_attempt_id: 'node-a',
                  build_id: 'build-a',
                  attempt_id: 'attempt-a',
                  operation_id: 'operation-a',
                  jobs: ['job-a'],
                },
              },
            ]
          : [],
    })),
  };
  function view() {
    const router = createMemoryRouter([
      { path: '*', element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={run} /> },
    ]);
    return render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
  }
  const mounted = view();
  const activity = within(await screen.findByRole('region', { name: 'Agent activity' }));
  expect(await activity.findByText('Inspecting the project')).toBeTruthy();
  const status = within(activity.getByRole('status', { name: 'Latest agent message' }));
  expect(status.getByText('Waiting for test discovery')).toBeTruthy();
  expect(activity.getByRole('list', { name: 'Agent message history' }).textContent).toContain(
    'Prepared the tests',
  );
  expect(activity.queryByText('private-tool-output')).toBeNull();
  expect(activity.getByRole('link', { name: 'Open execution details' }).getAttribute('href')).toBe(
    '/builds/build-a?job_id=job-a',
  );
  expect(
    activity.getByRole('link', { name: 'Execution archives and artifacts' }).getAttribute('href'),
  ).toBe('/builds/build-a?job_id=job-a#build-artifacts');
  mounted.unmount();
  getJobEvents.mockClear();
  view();
  expect(await screen.findByText('Inspecting the project')).toBeTruthy();
  expect(getJobEvents.mock.calls[0]?.[1]).toEqual(expect.objectContaining({ afterSequence: 0 }));
});

it('discovers a Build created after opening the running Run without a page reload', async () => {
  vi.useFakeTimers();
  let available = false;
  const api = {
    ...factoryApi,
    getConfiguration: vi.fn(async () => configurationFixture()),
    getJob: vi.fn(async () => ({
      id: 'new-job',
      state: 'succeeded' as const,
      event_cursor: 1,
      terminal: null,
    })),
    getJobEvents: vi.fn(async () => ({
      cursor: 1,
      items: [
        {
          sequence: 1,
          kind: 'runner',
          occurred_at_unix_ms: 1,
          payload: {
            source: 'runner',
            event: {
              category: 'execution',
              data: {
                type: 'progress',
                progress: { message_id: 'b'.repeat(64), message: 'Started the next step' },
              },
            },
          },
        },
      ],
    })),
    listDiagnostics: vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection) => ({
      next_cursor: null,
      items:
        collection === 'builds' && available
          ? [
              {
                kind: 'build',
                record: {
                  id: 'new-build-record',
                  node_attempt_id: 'node-a',
                  build_id: 'new-build',
                  attempt_id: 'attempt',
                  operation_id: 'operation',
                  jobs: ['new-job'],
                },
              },
            ]
          : [],
    })),
  };
  const router = createMemoryRouter([
    {
      path: '*',
      element: <FactoryRunDiagnostics runRead={readyRunRead} api={api} run={runFixture()} />,
    },
  ]);
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  await act(() => vi.advanceTimersByTimeAsync(100));
  expect(api.getJobEvents).not.toHaveBeenCalled();
  available = true;
  await act(() => vi.advanceTimersByTimeAsync(10000));
  expect(screen.getByRole('list', { name: 'Agent message history' }).textContent).toContain(
    'Started the next step',
  );
});

it('keeps the active step ahead of retained history even when the Build journal is ordered differently', async () => {
  const run = runFixture();
  run.diagnostics.current_nodes = [
    { ...run.diagnostics.current_nodes[0]!, id: 'node-b', node: 'implementation' },
  ];
  const api = {
    ...factoryApi,
    getConfiguration: vi.fn(async () => configurationFixture()),
    getJob: vi.fn(async (id: string) => ({
      id,
      state: 'succeeded' as const,
      terminal: null,
      event_cursor: 0,
    })),
    listDiagnostics: vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection) => ({
      next_cursor: null,
      items:
        collection === 'builds'
          ? ['a', 'b'].map((key) => ({
              kind: 'build' as const,
              record: {
                id: `execution-${key}`,
                node_attempt_id: `node-${key}`,
                build_id: `build-${key}`,
                attempt_id: `attempt-${key}`,
                operation_id: `operation-${key}`,
                jobs: [`job-${key}`],
              },
            }))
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
  const activity = within(await screen.findByRole('region', { name: 'Agent activity' }));
  await activity.findByRole('heading', { name: 'implementation' });
  expect(
    activity.getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent),
  ).toEqual(['implementation', 'node-a']);
});

it('shows the active step before Build creation and replaces preparation with its Job messages', async () => {
  vi.useFakeTimers();
  let created = false;
  const run = runFixture();
  run.state = 'running';
  run.diagnostics.current_nodes = [
    { ...run.diagnostics.current_nodes[0]!, id: 'implementation-attempt', node: 'implementation' },
  ];
  const api = {
    ...factoryApi,
    getConfiguration: vi.fn(async () => configurationFixture()),
    getJob: vi.fn(async () => ({
      id: 'implementation-job',
      state: 'succeeded' as const,
      terminal: null,
      event_cursor: 1,
    })),
    getJobEvents: vi.fn(async () => ({
      cursor: 1,
      items: [
        {
          sequence: 1,
          kind: 'runner',
          occurred_at_unix_ms: 1000,
          payload: {
            source: 'runner',
            event: {
              category: 'execution',
              data: { type: 'progress', progress: { message: 'Implementing the requested fix' } },
            },
          },
        },
      ],
    })),
    listDiagnostics: vi.fn<FactoryApi['listDiagnostics']>(async (_run, collection) => ({
      next_cursor: null,
      items:
        collection === 'builds' && created
          ? [
              {
                kind: 'build',
                record: {
                  id: 'implementation-build-record',
                  node_attempt_id: 'implementation-attempt',
                  build_id: 'implementation-build',
                  attempt_id: 'attempt',
                  operation_id: 'operation',
                  jobs: ['implementation-job'],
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
  await act(() => vi.advanceTimersByTimeAsync(100));
  const activity = within(screen.getByRole('region', { name: 'Agent activity' }));
  expect(activity.getByRole('heading', { name: 'implementation' })).toBeTruthy();
  expect(activity.getByText('Waiting for execution details.')).toBeTruthy();
  expect(api.getJob).not.toHaveBeenCalled();
  created = true;
  await act(() => vi.advanceTimersByTimeAsync(10000));
  expect(activity.getAllByRole('heading', { name: 'implementation' })).toHaveLength(1);
  expect(activity.queryByText('Waiting for execution details.')).toBeNull();
  expect(activity.getByRole('list', { name: 'Agent message history' }).textContent).toContain(
    'Implementing the requested fix',
  );
});
