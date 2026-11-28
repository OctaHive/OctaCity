// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter } from 'react-router-dom';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { createConsoleQueryClient } from '../app/query';
import type { JobEventResource, JobEventSource } from '../api/jobEvents';
import { AgentActivity } from './AgentActivity';

afterEach(cleanup);
const message: JobEventResource = {
  sequence: 1,
  occurred_at_unix_ms: 1000,
  kind: 'runner',
  payload: {
    source: 'runner',
    event: {
      category: 'execution',
      data: {
        type: 'progress',
        progress: {
          message_id: 'a'.repeat(64),
          message: 'Waiting for test discovery',
        },
      },
    },
  },
};
function show(source: JobEventSource) {
  return render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <MemoryRouter>
        <AgentActivity source={source} jobId="job" detailsHref="/builds/build?job=job" />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}
it('shows the final history event above an earlier model result after the Job succeeds', async () => {
  const items: JobEventResource[] = [
    {
      ...message,
      payload: {
        source: 'runner',
        event: {
          category: 'execution',
          data: {
            type: 'progress',
            progress: { message_id: 'a'.repeat(64), message: '{"prepared":true}' },
          },
        },
      },
    },
    {
      sequence: 2,
      occurred_at_unix_ms: 2000,
      kind: 'agent',
      payload: {
        source: 'agent',
        event: { type: 'state_changed', state: 'completing' },
      },
    },
  ];
  show({
    getJob: async () => ({ id: 'job', state: 'succeeded', terminal: null, event_cursor: 2 }),
    getJobEvents: async () => ({ items, cursor: 2 }),
  });
  const latest = within(await screen.findByRole('status', { name: 'Latest agent message' }));
  expect(await latest.findByText('Recording the execution result')).toBeTruthy();
  expect(latest.queryByText('{"prepared":true}')).toBeNull();
  expect(
    within(screen.getByRole('list', { name: 'Agent message history' })).getByText(
      '{"prepared":true}',
    ),
  ).toBeTruthy();
});
it('keeps the last agent message when later resource samples exceed the raw event window', async () => {
  const items: JobEventResource[] = [
    message,
    ...Array.from({ length: 600 }, (_, i) => ({
      sequence: i + 2,
      occurred_at_unix_ms: i + 2000,
      kind: 'agent',
      payload: { source: 'agent', event: { type: 'resource_usage', usage: { elapsed_ms: i } } },
    })),
  ];
  show({
    getJob: async () => ({ id: 'job', state: 'succeeded', terminal: null, event_cursor: 601 }),
    getJobEvents: vi.fn(async () => ({ items, cursor: 601 })),
  });
  expect(
    await within(await screen.findByRole('status', { name: 'Latest agent message' })).findByText(
      'Waiting for test discovery',
    ),
  ).toBeTruthy();
  expect(screen.getByRole('list', { name: 'Agent message history' }).textContent).toContain(
    'Waiting for test discovery',
  );
});
it('shows observed command boundaries without promoting private arguments or output into the trajectory', async () => {
  const items = [
    message,
    {
      sequence: 2,
      occurred_at_unix_ms: 2000,
      kind: 'runner',
      payload: {
        source: 'runner',
        event: {
          category: 'execution',
          data: {
            type: 'progress',
            progress: {
              message: 'private invocation canary',
              observation: {
                operation_id: 'b'.repeat(64),
                phase: 'started',
                observed_at_unix_ms: 2000,
                operation: { kind: 'command', exit_code: null, failed: null },
              },
            },
          },
        },
      },
    },
  ];
  show({
    getJob: async () => ({ id: 'job', state: 'succeeded', terminal: null, event_cursor: 2 }),
    getJobEvents: async () => ({ items, cursor: 2 }),
  });
  expect(await screen.findByText('Running a command', { selector: 'li p' })).toBeTruthy();
  expect(screen.queryByText('private invocation canary')).toBeNull();
});

it('lets the operator read earlier retained trajectory pages without replacing the latest status', async () => {
  const items: JobEventResource[] = Array.from({ length: 600 }, (_, i) => ({
    ...message,
    sequence: i + 1,
    payload: {
      source: 'runner',
      event: {
        category: 'execution',
        data: {
          type: 'progress',
          progress: {
            message_id: (i + 1).toString(16).padStart(64, '0'),
            message: `Agent update ${i + 1}`,
          },
        },
      },
    },
  }));
  const getJobEvents: JobEventSource['getJobEvents'] = async (_job, request) => {
    const page = items.filter((e) => e.sequence > request.afterSequence).slice(0, 256);
    return { items: page, cursor: page.at(-1)?.sequence ?? request.afterSequence };
  };
  show({
    getJob: async () => ({ id: 'job', state: 'succeeded', terminal: null, event_cursor: 600 }),
    getJobEvents,
  });
  const status = within(await screen.findByRole('status', { name: 'Latest agent message' }));
  expect(await status.findByText('Agent update 600')).toBeTruthy();
  expect(status.getByText('Succeeded')).toBeTruthy();
  expect(screen.queryByText('Agent update 1')).toBeNull();
  await userEvent.click(screen.getByRole('button', { name: 'History from beginning' }));
  expect(await screen.findByText('Agent update 1')).toBeTruthy();
  expect(status.getByText('Agent update 600')).toBeTruthy();
  await userEvent.click(screen.getByRole('button', { name: 'Next history page' }));
  expect(await screen.findByText('Agent update 257')).toBeTruthy();
});

it('shows reported plan activity and distinguishes a file edit starting from completing', async () => {
  const event = (sequence: number, progress: object): JobEventResource => ({
    sequence,
    occurred_at_unix_ms: sequence,
    kind: 'runner',
    payload: {
      source: 'runner',
      event: { category: 'execution', data: { type: 'progress', progress } },
    },
  });
  const items = [
    event(1, { message: 'Codex updated its plan' }),
    event(2, {
      message: 'private source canary',
      observation: {
        operation_id: 'a'.repeat(64),
        phase: 'started',
        observed_at_unix_ms: 2,
        operation: { kind: 'file', path: 'ui/app.tsx', change: 'modified', failed: null },
      },
    }),
  ];
  show({
    getJob: async () => ({ id: 'job', state: 'succeeded', terminal: null, event_cursor: 2 }),
    getJobEvents: async () => ({ items, cursor: 2 }),
  });
  expect(await screen.findByText('Codex updated its plan')).toBeTruthy();
  expect(screen.getByText('Editing file: ui/app.tsx', { selector: 'li p' })).toBeTruthy();
  expect(screen.queryByText('File changed: ui/app.tsx')).toBeNull();
  expect(screen.queryByText('private source canary')).toBeNull();
});

it('shows positive preparation refusal evidence even when the runner never started', async () => {
  const items: JobEventResource[] = [
    {
      sequence: 1,
      kind: 'agent',
      occurred_at_unix_ms: 1000,
      payload: { source: 'agent', event: { type: 'state_changed', state: 'preparing' } },
    },
    {
      sequence: 2,
      kind: 'agent',
      occurred_at_unix_ms: 2000,
      payload: { source: 'agent', event: { type: 'execution_not_started', elapsed_millis: 5535 } },
    },
    {
      sequence: 3,
      kind: 'agent',
      occurred_at_unix_ms: 3000,
      payload: { source: 'agent', event: { type: 'state_changed', state: 'completing' } },
    },
  ];
  show({
    getJob: async () => ({ id: 'job', state: 'failed', terminal: null, event_cursor: 3 }),
    getJobEvents: async () => ({ items, cursor: 3 }),
  });
  expect(
    await screen.findByText('Preparing the execution environment', { selector: 'li p' }),
  ).toBeTruthy();
  expect(
    screen.getByText('Execution did not start. Environment preparation failed.', {
      selector: 'li p',
    }),
  ).toBeTruthy();
  expect(
    within(screen.getByRole('status', { name: 'Latest agent message' })).getByText(
      'Execution did not start. Environment preparation failed.',
    ),
  ).toBeTruthy();
});

it('shows retained private command text with its observed status in live and earlier history', async () => {
  const command = 'pnpm test --token=*****\nnode scripts/check.mjs';
  const items: JobEventResource[] = ['started', 'completed'].map((phase, index) => ({
    sequence: index + 1,
    occurred_at_unix_ms: index + 1000,
    kind: 'runner',
    payload: {
      source: 'runner',
      event: {
        category: 'execution',
        data: {
          type: 'progress',
          progress: {
            message_id: (index === 0 ? 'a' : 'b').repeat(64),
            message: command,
            observation: {
              operation_id: 'c'.repeat(64),
              phase,
              observed_at_unix_ms: index + 1000,
              operation: {
                kind: 'command',
                exit_code: index === 0 ? null : 17,
                failed: index === 0 ? null : true,
              },
            },
          },
        },
      },
    },
  }));
  show({
    getJob: async () => ({ id: 'job', state: 'failed', terminal: null, event_cursor: 2 }),
    getJobEvents: async () => ({ items, cursor: 2 }),
  });
  const history = within(await screen.findByRole('list', { name: 'Agent message history' }));
  expect(
    await history.findByText(`Running a command\n${command}`, {
      exact: true,
      normalizer: (s) => s,
    }),
  ).toBeTruthy();
  expect(
    history.getByText(`Command failed\n${command}`, { exact: true, normalizer: (s) => s }),
  ).toBeTruthy();
  const latest = within(screen.getByRole('status', { name: 'Latest agent message' }));
  expect(
    latest.getByText(`Command failed\n${command}`, { exact: true, normalizer: (s) => s }),
  ).toBeTruthy();
  await userEvent.click(screen.getByRole('button', { name: 'History from beginning' }));
  expect(
    await within(screen.getByRole('list', { name: 'Agent message history' })).findByText(
      `Running a command\n${command}`,
      { exact: true, normalizer: (s) => s },
    ),
  ).toBeTruthy();
});
