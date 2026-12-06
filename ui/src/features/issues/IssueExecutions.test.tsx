// @vitest-environment jsdom
import { cleanup, screen, within, waitFor, act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it } from 'vitest';
import { queryKeys } from '../../app/query';
import { issue, setup } from '../../../tests/fixtures/issueTestSupport';

afterEach(cleanup);
const card = `/projects/delivery/issues/${issue.id}`;
it('keeps manual Issues available and explains missing acceptance before any execution', async () => {
  const { api } = setup(card);
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  expect(
    await screen.findByText('Add acceptance criteria before starting a pipeline.'),
  ).toBeTruthy();
  await userEvent.click(screen.getByRole('button', { name: 'Add acceptance criteria' }));
  expect(await screen.findByRole('textbox', { name: 'Acceptance criteria' })).toBeTruthy();
  expect(api.create).not.toHaveBeenCalled();
});

it('reads an exact historical execution after reload and preserves selection across card sections', async () => {
  const { executions, router } = setupExecution(`${card}?section=runs&execution=old-request`);
  executions.get.mockResolvedValue(executionFixture('admitted', 'old-request'));
  expect(await screen.findByRole('link', { name: 'Open Run' })).toBeTruthy();
  expect(executions.get).toHaveBeenCalledWith(
    'delivery',
    issue.id,
    'old-request',
    expect.any(AbortSignal),
  );
  await userEvent.click(screen.getByRole('link', { name: 'Activity' }));
  expect(new URLSearchParams(router.state.location.search).get('execution')).toBe('old-request');
  await userEvent.click(screen.getByRole('link', { name: 'Runs' }));
  expect(await screen.findByRole('link', { name: 'Open Run' })).toBeTruthy();
  expect(executions.start).not.toHaveBeenCalled();
});

it('resumes a lost response and pending preparation with frozen inputs even after requirements are removed', async () => {
  const { api, executions, router } = setupExecution();
  executions.start
    .mockRejectedValueOnce(
      new ManagementApiError({
        code: 'transport_failure',
        message: 'Response lost',
        status: null,
        requestId: null,
        retryAfterMilliseconds: null,
      }),
    )
    .mockResolvedValueOnce({ disposition: 'replayed', resource: executionFixture('pending') });
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  await screen.findByRole('combobox', { name: 'Factory Configurations' });
  await userEvent.click(await screen.findByRole('button', { name: 'Review pipeline launch' }));
  await userEvent.click(screen.getByRole('button', { name: 'Confirm pipeline launch' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Retry same command' }));
  await screen.findByRole('button', { name: 'Resume preparation' });
  expect(screen.queryByRole('dialog')).toBeNull();
  await userEvent.click(screen.getByRole('link', { name: 'Activity' }));
  api.get.mockResolvedValue({
    ...issue,
    version: 2,
    content: { ...issue.content, title: 'New requirements', acceptance: null },
  });
  await userEvent.click(screen.getByRole('button', { name: 'Refresh task' }));
  await screen.findByRole('heading', { name: 'ISS-42 · New requirements' });
  expect(screen.getByRole('button', { name: 'Start pipeline' })).toHaveProperty('disabled', true);
  await userEvent.click(screen.getByRole('button', { name: 'Resume preparation' }));
  expect(await screen.findByRole('link', { name: 'Open Run' })).toBeTruthy();
  expect(new URLSearchParams(router.state.location.search).get('section')).toBe('activity');
  expect(executions.start).toHaveBeenCalledTimes(3);
  for (const call of executions.start.mock.calls.slice(1))
    expect(call).toEqual(executions.start.mock.calls[0]);
  expect(executions.start.mock.calls[2]?.[3]['If-Match']).toBe('"1"');
  expect(new URLSearchParams(window.location.search).get('Idempotency-Key')).toBeNull();
});

it('clears previous result selection when pipeline admission selects another execution', async () => {
  const { executions, router } = setupExecution(
    `${card}?section=results&execution=old-request&result_collection=decisions&result_after=original-result-page&result_id=old-decision`,
  );
  const original = executionFixture('admitted', 'old-request');
  const later = executionFixture('admitted', 'later-request');
  if (!later.association) throw new Error('admitted execution fixture');
  later.association.work_id = 'later-work';
  later.association.run_id = 'later-run';
  executions.get.mockImplementation(async (_p, _i, id) =>
    id === 'later-request' ? later : original,
  );
  executions.start.mockResolvedValue({ disposition: 'applied', resource: later });
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  await screen.findByRole('combobox', { name: 'Factory Configurations' });
  await userEvent.click(await screen.findByRole('button', { name: 'Review pipeline launch' }));
  await userEvent.click(screen.getByRole('button', { name: 'Confirm pipeline launch' }));
  await within(screen.getByRole('dialog')).findByRole('link', { name: 'Open Run' });
  const selected = new URLSearchParams(router.state.location.search);
  expect(selected.get('execution')).toBe('later-request');
  expect(selected.get('result_after')).toBeNull();
  expect(selected.get('result_id')).toBeNull();
  expect(selected.get('result_collection')).toBe('decisions');
});

it('requires a fresh review after a stale conflict, preserves inputs, and gives later executions new keys', async () => {
  const { executions, api, router } = setupExecution();
  executions.start.mockRejectedValueOnce(
    new ManagementApiError({
      code: 'conflict',
      message: 'Task changed',
      status: 409,
      requestId: null,
      retryAfterMilliseconds: null,
    }),
  );
  const first = executionFixture();
  first.intent.expected_version = 2;
  const later = executionFixture('admitted', 'request-two');
  later.intent.expected_version = 2;
  if (later.association) later.association.run_id = 'later-run';
  executions.start
    .mockResolvedValueOnce({ disposition: 'applied', resource: first })
    .mockResolvedValueOnce({ disposition: 'applied', resource: later });
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  await screen.findByRole('combobox', { name: 'Factory Configurations' });
  await userEvent.click(await screen.findByRole('combobox', { name: 'Source' }));
  await userEvent.click(screen.getByRole('option', { name: 'Exact revision' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Exact revision' }), 'preserved-sha');
  await userEvent.click(screen.getByRole('button', { name: 'Review pipeline launch' }));
  await userEvent.click(screen.getByRole('button', { name: 'Confirm pipeline launch' }));
  await screen.findByText('Task changed');
  api.get.mockResolvedValue({
    ...issue,
    version: 2,
    content: { ...issue.content, acceptance: 'New acceptance' },
  });
  await userEvent.click(screen.getByRole('button', { name: 'Refresh current data' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(screen.getByRole('textbox', { name: 'Exact revision' })).toHaveProperty(
    'value',
    'preserved-sha',
  );
  await userEvent.click(screen.getByRole('button', { name: 'Review pipeline launch' }));
  expect(screen.getByRole('dialog').textContent).toContain('Task version 2');
  await userEvent.click(screen.getByRole('button', { name: 'Confirm pipeline launch' }));
  await within(screen.getByRole('dialog')).findByRole('link', { name: 'Open Run' });
  await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Close' }));
  await userEvent.click(screen.getByRole('button', { name: 'Review pipeline launch' }));
  await userEvent.click(screen.getByRole('button', { name: 'Confirm pipeline launch' }));
  await within(screen.getByRole('dialog')).findByRole('link', { name: 'Open Run' });
  expect(new URLSearchParams(router.state.location.search).get('execution')).toBe('request-two');
  expect(
    within(screen.getByRole('dialog')).getByRole('link', { name: 'Open Run' }).getAttribute('href'),
  ).toBe('/factory/later-run');
  const keys = executions.start.mock.calls.map((call) => call[3]['Idempotency-Key']);
  expect(new Set(keys).size).toBe(3);
  expect(executions.start.mock.calls.map((call) => call[3]['If-Match'])).toEqual([
    '"1"',
    '"2"',
    '"2"',
  ]);
});

it('shows setup remediation and keeps execution unavailable when no pipeline is configured', async () => {
  const { listConfigurations, executions } = setupExecution();
  listConfigurations.mockResolvedValue({ items: [], next_cursor: null, total: 0 });
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  await screen.findByText(
    'Optional Factory mode is not configured. Ordinary CI/CD remains available.',
  );
  expect(screen.getByRole('link', { name: 'Configure a pipeline' }).getAttribute('href')).toBe(
    '/factory?project_id=delivery',
  );
  expect(screen.getByRole('button', { name: 'Review pipeline launch' })).toHaveProperty(
    'disabled',
    true,
  );
  expect(screen.getByRole('button', { name: 'Edit requirements' })).toHaveProperty(
    'disabled',
    false,
  );
  expect(executions.start).not.toHaveBeenCalled();
});

it('keeps pending and earlier requirements truthful while paging and refreshing history without writes', async () => {
  const { executions } = setupExecution(`${card}?section=runs&execution=pending-request`, 2);
  executions.get.mockResolvedValue(executionFixture('pending', 'pending-request'));
  executions.list.mockResolvedValueOnce({
    items: [executionFixture()],
    next_cursor: 'opaque.cursor',
    observation: 'request-watermark-v1',
    watermark: 1,
    issue_version: 1,
  });
  expect(
    await screen.findByText(
      'This execution uses earlier requirements. Current edits apply to a later execution.',
    ),
  ).toBeTruthy();
  expect(screen.queryByRole('link', { name: 'Open Run' })).toBeNull();
  await userEvent.click(await screen.findByRole('button', { name: 'Next page' }));
  await waitFor(() =>
    expect(executions.list).toHaveBeenCalledWith(
      'delivery',
      issue.id,
      'opaque.cursor',
      expect.any(AbortSignal),
    ),
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Refresh executions' }));
  expect(executions.start).not.toHaveBeenCalled();
});

it('preserves execution selection when opening requirements history and its revision', async () => {
  const { router } = setupExecution(`${card}?execution=old-request`);
  await userEvent.click(await screen.findByRole('link', { name: 'Open full status history' }));
  expect(new URLSearchParams(router.state.location.search).get('execution')).toBe('old-request');
  await userEvent.click(await screen.findByRole('link', { name: 'Read task version 1' }));
  expect(new URLSearchParams(router.state.location.search).get('execution')).toBe('old-request');
});

it('explains disabled pipeline setup instead of offering an empty selector', async () => {
  const { listConfigurations, configuration } = setupExecution();
  listConfigurations.mockResolvedValue({
    items: [{ ...configuration, enabled: false, created_at_unix_ms: 1, published_at_unix_ms: 1 }],
    next_cursor: null,
    total: 1,
  });
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  expect(
    await screen.findByText(
      'Optional Factory mode is not configured. Ordinary CI/CD remains available.',
    ),
  ).toBeTruthy();
  expect(screen.getByRole('button', { name: 'Review pipeline launch' })).toHaveProperty(
    'disabled',
    true,
  );
});

it('labels the manual risk and explains the scope of priority and risk', async () => {
  setupExecution();
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  const form = await screen.findByRole('region', { name: 'Start pipeline' });
  expect(within(form).getByRole('spinbutton', { name: 'Work priority' })).toHaveProperty(
    'value',
    '0',
  );
  expect(within(form).getByRole('combobox', { name: 'Work risk' }).textContent).toBe('low');
  expect(within(form).getByText('Work risk')).toBeTruthy();
  expect(within(form).getByText(/priority and risk apply to this run only/i)).toBeTruthy();
});

it('distinguishes named pipelines and preserves the exact configuration selected for review', async () => {
  const { configuration, listConfigurations, getConfiguration, executions } = setupExecution();
  const summary = {
    ...configuration,
    enabled: true,
    created_at_unix_ms: 1,
    published_at_unix_ms: 1,
  };
  listConfigurations.mockResolvedValue({
    items: [
      { ...summary, id: 'configuration-a', flow_name: 'Delivery' },
      { ...summary, id: 'configuration-b', version: 3, flow_name: 'Triage' },
      { ...summary, id: 'configuration-c' },
    ],
    next_cursor: null,
    total: 3,
  });
  const details = configurationFixture();
  getConfiguration.mockImplementation(async (id, version) => ({
    ...details,
    configuration: { ...details.configuration, reference: { ...configuration, id, version } },
  }));

  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  const picker = await screen.findByRole('combobox', { name: 'Factory Configurations' });
  await userEvent.click(picker);
  expect(screen.getByRole('option', { name: /Delivery · v1/ })).toBeTruthy();
  expect(
    screen.getByRole('option', { name: /Factory Configuration.*configuration-c/ }),
  ).toBeTruthy();
  await userEvent.click(screen.getByRole('option', { name: /Triage · v3/ }));
  await userEvent.click(await screen.findByRole('button', { name: 'Review pipeline launch' }));

  const dialog = await screen.findByRole('dialog');
  expect(dialog.textContent).toContain('Triage · v3');
  expect(executions.review).toHaveBeenCalledWith(
    'delivery',
    issue.id,
    expect.objectContaining({
      target: expect.objectContaining({
        configuration_id: 'configuration-b',
        configuration_version: 3,
      }),
    }),
    issue.version,
    expect.any(AbortSignal),
  );
  expect(executions.start).not.toHaveBeenCalled();
});

it('retains visible target choices but disables confirmation after an unavailable refresh', async () => {
  const { projects, queryClient } = setupExecution();
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Review pipeline launch' })).toHaveProperty(
      'disabled',
      false,
    ),
  );
  projects.getRepository.mockRejectedValue(
    new ManagementApiError({
      code: 'unavailable',
      status: 503,
      message: 'Safe repository outage',
      requestId: null,
      retryAfterMilliseconds: null,
    }),
  );
  await queryClient.invalidateQueries({ queryKey: queryKeys.repository('repo', 2) });
  expect(await screen.findByText(/Refresh failed. Showing the last loaded/)).toBeTruthy();
  expect(screen.getByRole('combobox', { name: 'Repository' }).textContent).toContain(
    'Application source',
  );
  expect(screen.getByRole('button', { name: 'Review pipeline launch' })).toHaveProperty(
    'disabled',
    true,
  );
});

it('keeps execution review independent of Issue transition-choice authority', async () => {
  const { api } = setupExecution();
  api.transitions.mockRejectedValue(
    new ManagementApiError({
      code: 'forbidden',
      status: 403,
      message: 'Manual moves forbidden',
      requestId: null,
      retryAfterMilliseconds: null,
    }),
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Review pipeline launch' })).toHaveProperty(
      'disabled',
      false,
    ),
  );
  expect(await screen.findByText('Manual moves forbidden')).toBeTruthy();
});

it('retains selected execution metadata with a stale notice after a failed status refresh', async () => {
  const { executions } = setupExecution(`${card}?section=runs&execution=old-request`);
  await screen.findByRole('link', { name: 'Open Run' });
  executions.get.mockRejectedValue(
    new ManagementApiError({
      code: 'forbidden',
      status: 403,
      message: 'Status permission changed',
      requestId: null,
      retryAfterMilliseconds: null,
    }),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Refresh executions' }));
  expect(await screen.findByText(/Refresh failed. Showing the last loaded/)).toBeTruthy();
  expect(screen.getByRole('link', { name: 'Open Run' })).toBeTruthy();
  expect(executions.start).not.toHaveBeenCalled();
});

it.each(['after rendering', 'during navigation'] as const)(
  'does not rewrite another page when a submitted execution returns %s after leaving the card',
  async (timing) => {
    const { router, executions } = setupExecution();
    let respond: ((value: Awaited<ReturnType<IssueExecutionsApi['start']>>) => void) | undefined;
    executions.start.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          respond = resolve;
        }),
    );
    await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Review pipeline launch' })).toHaveProperty(
        'disabled',
        false,
      ),
    );
    await userEvent.click(screen.getByRole('button', { name: 'Review pipeline launch' }));
    await userEvent.click(screen.getByRole('button', { name: 'Confirm pipeline launch' }));
    await waitFor(() => expect(executions.start).toHaveBeenCalledTimes(1));
    if (!respond) throw new Error('execution command must be pending');
    const complete = respond;
    await act(async () => {
      const navigation = router.navigate('/projects/delivery/issues');
      if (timing === 'during navigation')
        complete({ disposition: 'applied', resource: executionFixture() });
      await navigation;
    });
    await screen.findByRole('heading', { name: 'Tasks', level: 1 });
    if (timing === 'after rendering')
      await act(async () => {
        complete({ disposition: 'applied', resource: executionFixture() });
      });
    expect(router.state.location.pathname).toBe('/projects/delivery/issues');
    expect(router.state.location.search).toBe('');
  },
);

it('selects the returned execution on a card URL with a trailing slash', async () => {
  const { router } = setupExecution(`${card}/?section=activity`);
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'Review pipeline launch' })).toHaveProperty(
      'disabled',
      false,
    ),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Review pipeline launch' }));
  await userEvent.click(screen.getByRole('button', { name: 'Confirm pipeline launch' }));
  await within(screen.getByRole('dialog')).findByRole('link', { name: 'Open Run' });
  expect(router.state.location.pathname).toBe(`${card}/`);
  const search = new URLSearchParams(router.state.location.search);
  expect(search.get('execution')).toBe('request-one');
  expect(search.get('section')).toBe('activity');
});

// Application composition reuses existing visible Factory/Repository reads.
it('reviews pinned pipeline inputs and admits through the Issue HTTP command only after confirmation', async () => {
  const { executions, configuration } = setupExecution();
  const before = JSON.stringify(localStorage);
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  await screen.findByRole('combobox', { name: 'Factory Configurations' });
  await userEvent.click(await screen.findByRole('combobox', { name: 'Source' }));
  await userEvent.click(screen.getByRole('option', { name: 'Exact revision' }));
  await userEvent.type(screen.getByRole('textbox', { name: 'Exact revision' }), 'reviewed-sha');
  await userEvent.click(screen.getByRole('button', { name: 'Review pipeline launch' }));
  const dialog = await screen.findByRole('dialog');
  expect(dialog.textContent).toContain('Task version 1');
  expect(dialog.textContent).toContain('Application source · v2');
  expect(dialog.textContent).toContain('reviewed-sha');
  expect(dialog.textContent).toContain('Check checkout works');
  expect(executions.start).not.toHaveBeenCalled();
  await userEvent.click(within(dialog).getByRole('button', { name: 'Confirm pipeline launch' }));
  expect((await within(dialog).findByRole('link', { name: 'Open Run' })).getAttribute('href')).toBe(
    '/factory/retained-run',
  );
  expect(executions.start).toHaveBeenCalledWith(
    'delivery',
    issue.id,
    {
      target: {
        configuration_id: configuration.id,
        configuration_version: configuration.version,
        repository_id: 'repo',
        repository_version: 2,
        source: { kind: 'exact_revision', value: 'reviewed-sha' },
        mapping: 'title_description_acceptance_v1',
      },
      classification: { priority: 0, risk: 'low', metadata: {} },
    },
    { 'If-Match': '"1"', 'Idempotency-Key': expect.any(String) },
  );
  expect(JSON.stringify(localStorage)).toBe(before);
});

import { ManagementApiError } from '../../api/client';
import { executionFixture } from '../../../tests/fixtures/issueExecutions';
import type { IssueExecutionsApi } from './executionApi';
import { configurationFixture } from '../../../tests/fixtures/factory';
import { setupExecution } from '../../../tests/fixtures/issueExecutionSupport';

it('reads original Artifact execution lineage without inventing a reviewed request and preserves it across sections', async () => {
  const { executions, legacy, router } = setupExecution(`${card}?section=runs&work=legacy-work`);
  expect(
    await screen.findByText(
      'Original Artifact inputs are authoritative. No reviewed requirements revision was recorded.',
    ),
  ).toBeTruthy();
  expect(screen.getByRole('link', { name: 'Open original Run' }).getAttribute('href')).toBe(
    '/factory/retained-run',
  );
  expect(legacy.getWork).toHaveBeenCalledWith(
    'delivery',
    issue.id,
    'legacy-work',
    expect.any(AbortSignal),
  );
  expect(screen.queryByText('No visible executions')).toBeNull();
  expect(screen.getByText('No visible execution requests')).toBeTruthy();
  expect(executions.get).not.toHaveBeenCalled();
  expect(executions.start).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole('link', { name: 'Activity' }));
  expect(new URLSearchParams(router.state.location.search).get('work')).toBe('legacy-work');
  await userEvent.click(screen.getByRole('link', { name: 'Runs' }));
  expect(await screen.findByRole('link', { name: 'Open original Run' })).toBeTruthy();
});

it('can restart legacy history after its continuation expires', async () => {
  const { legacy } = setupExecution(`${card}?section=runs`);
  const association = (await legacy.getWork()).association;
  legacy.listLegacy.mockImplementation(async (_project, _issue, after) => {
    if (after)
      throw new ManagementApiError({
        code: 'conflict',
        status: 409,
        message: 'History changed',
        requestId: null,
        retryAfterMilliseconds: null,
      });
    return { items: [association], next_cursor: 'old-observation', observation: 'initial' };
  });
  await userEvent.click(await screen.findByRole('button', { name: 'Next page' }));
  await screen.findByText('History changed');
  await userEvent.click(screen.getByRole('button', { name: 'First page' }));
  await screen.findByRole('button', { name: 'Next page' });
  expect(legacy.listLegacy.mock.calls.at(-1)?.[2]).toBeNull();
});

it('opens original legacy stages and results inside the same card without a request', async () => {
  const { executions } = setupExecution(`${card}?section=runs&work=legacy-work`);
  await screen.findByRole('link', { name: 'Open original Run' });
  await screen.findByRole('region', { name: 'Execution stages' });
  await userEvent.click(screen.getByRole('link', { name: 'Results' }));
  await screen.findByRole('combobox', { name: 'Result collection' });
  expect(
    screen.queryByText('Choose an execution in Runs to inspect its original results.'),
  ).toBeNull();
  const results = screen.getByRole('region', { name: 'Execution results' });
  await userEvent.click(within(results).getByRole('link', { name: 'Artifacts' }));
  await screen.findByRole('heading', { name: 'Execution artifacts' });
  await userEvent.click(within(results).getByRole('link', { name: 'Checks' }));
  await screen.findByText('Select a retained candidate.');
  expect(executions.get).not.toHaveBeenCalled();
  expect(executions.start).not.toHaveBeenCalled();
});

it('does not open another task association returned for selected Work', async () => {
  const { legacy, executions } = setupExecution(`${card}?section=runs&work=legacy-work`);
  legacy.getWork.mockResolvedValue({
    association: { project_id: 'delivery', issue_id: 'another-issue', work_id: 'legacy-work' },
    run: { availability: 'unavailable' },
  });
  await screen.findByRole('alert');
  expect(screen.queryByRole('link', { name: 'Open original Run' })).toBeNull();
  expect(screen.queryByRole('region', { name: 'Execution stages' })).toBeNull();
  expect(executions.get).not.toHaveBeenCalled();
  expect(executions.start).not.toHaveBeenCalled();
});

it('pins an explicitly selected earlier Issue run in the confirmed manual launch', async () => {
  const { executions, getConfiguration } = setupExecution();
  const details = configurationFixture();
  details.configuration.reference.project_id = 'delivery';
  details.configuration.flow.accepted_predecessor = {
    definition: details.configuration.flow.closure.definitions[0]!.reference,
    terminal: 'accepted',
    outcomes: ['accepted'],
  };
  getConfiguration.mockResolvedValue(details);
  const earlier = executionFixture('admitted', 'triage-request');
  const pending = executionFixture('pending', 'pending-request');
  executions.list.mockResolvedValue({
    items: [earlier, pending],
    next_cursor: null,
    observation: 'request-watermark-v1',
    watermark: 2,
    issue_version: 1,
  });
  await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
  expect(screen.queryByRole('checkbox', { name: 'Use a result from an earlier run' })).toBeNull();
  await userEvent.click(await screen.findByRole('combobox', { name: 'Earlier Issue run' }));
  expect(screen.queryByRole('option', { name: /pending-request/ })).toBeNull();
  await userEvent.click(screen.getByRole('option', { name: /triage-request/ }));
  await userEvent.click(screen.getByRole('button', { name: 'Review pipeline launch' }));
  const confirmation = screen.getByRole('dialog');
  expect(confirmation.textContent).toContain('retained-run');
  await userEvent.click(
    within(confirmation).getByRole('button', { name: 'Confirm pipeline launch' }),
  );
  expect(executions.start).toHaveBeenCalledWith(
    'delivery',
    issue.id,
    expect.objectContaining({
      target: expect.objectContaining({ predecessor_run: 'retained-run' }),
    }),
    expect.objectContaining({ 'If-Match': '"1"' }),
  );
});

it.each(['confirmation', 'history'])(
  'explains a full Run allowance in the %s view',
  async (view) => {
    const { executions } = setupExecution(
      view === 'history' ? `${card}?section=runs&execution=request-one` : card,
    );
    const waiting = {
      ...executionFixture('pending'),
      preparation_blocker: {
        kind: 'run_limit' as const,
        active_runs: 1,
        max_active_runs: 1,
        observed_at: 100,
      },
    };
    executions.get.mockResolvedValue(waiting);
    executions.start.mockResolvedValue({ disposition: 'replayed', resource: waiting });
    if (view === 'confirmation') {
      await userEvent.click(await screen.findByRole('button', { name: 'Start pipeline' }));
      await screen.findByRole('combobox', { name: 'Factory Configurations' });
      await userEvent.click(await screen.findByRole('button', { name: 'Review pipeline launch' }));
      await userEvent.click(screen.getByRole('button', { name: 'Confirm pipeline launch' }));
    }
    expect(await screen.findByText(/active Run limit.*1.*1/i)).toBeTruthy();
    expect(screen.queryByText(/Preparation is running/i)).toBeNull();
    expect(screen.queryByRole('link', { name: 'Open Run' })).toBeNull();
    expect(executions.start).toHaveBeenCalledTimes(view === 'confirmation' ? 1 : 0);
  },
);

it.each([
  [
    'invalid_request',
    /Preparation failed: the selected inputs or pipeline bindings were rejected/i,
  ],
  ['timed_out', /Preparation stopped because its time limit expired/i],
] as const)(
  'shows a retained late %s cause when Issue history is refreshed',
  async (failure, message) => {
    const { executions } = setupExecution(`${card}?section=runs&execution=request-one`);
    executions.get.mockResolvedValue(executionFixture('pending'));
    const selected = await screen.findByRole('region', { name: 'Selected execution' });
    await within(selected).findByText(/Preparation pending/i);
    executions.get.mockResolvedValue({
      ...executionFixture('pending'),
      preparation_blocker: { kind: 'failed', failure, observed_at: 100 },
    });
    await userEvent.click(screen.getByRole('button', { name: 'Refresh executions' }));
    expect(await within(selected).findByText(message)).toBeTruthy();
    expect(within(selected).queryByText(/Preparation pending/i)).toBeNull();
    expect(within(selected).queryByRole('link', { name: 'Open Run' })).toBeNull();
    expect(executions.start).not.toHaveBeenCalled();
  },
);
