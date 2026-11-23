import { expect, test } from '@playwright/test';
import { installOperatorFixture, FIXTURE_IDS } from './operatorFixture';

test('shows retained agent history and last-line status through the Run route after reload', async ({
  page,
}) => {
  await installOperatorFixture(page);
  await page.route(`**/api/v1/factory-runs/${FIXTURE_IDS.factoryRun}/builds*`, async (route) => {
    await route.fulfill({
      json: {
        next_cursor: null,
        items: [
          {
            kind: 'build',
            record: {
              id: 'execution-history',
              build_id: FIXTURE_IDS.build,
              attempt_id: 'attempt-history',
              operation_id: 'operation-history',
              node_attempt_id: 'node-a',
              jobs: ['job-history'],
            },
          },
        ],
      },
    });
  });
  await page.route('**/api/v1/jobs/job-history', async (route) => {
    await route.fulfill({
      json: { id: 'job-history', state: 'running', terminal: null, event_cursor: 3 },
    });
  });
  await page.route('**/api/v1/jobs/job-history/events*', async (route) => {
    const after = Number(new URL(route.request().url()).searchParams.get('after') ?? 0);
    const items = [
      {
        sequence: 1,
        kind: 'runner',
        occurred_at_unix_ms: 1000,
        payload: {
          source: 'runner',
          event: {
            schema_version: 5,
            sequence: 1,
            category: 'execution',
            data: {
              type: 'progress',
              progress: { message_id: 'a'.repeat(64), message: 'Inspecting the project' },
            },
          },
        },
      },
      {
        sequence: 2,
        kind: 'runner',
        occurred_at_unix_ms: 2000,
        payload: {
          source: 'runner',
          event: {
            schema_version: 5,
            sequence: 2,
            category: 'execution',
            data: {
              type: 'progress',
              progress: {
                message_id: 'b'.repeat(64),
                message: 'Prepared the tests\nWaiting for test discovery\n',
              },
            },
          },
        },
      },
      {
        sequence: 3,
        kind: 'agent',
        occurred_at_unix_ms: 3000,
        payload: {
          source: 'agent',
          event: { type: 'resource_usage', usage: { elapsed_ms: 3000 } },
        },
      },
    ].filter((event) => event.sequence > after);
    await route.fulfill({ json: { items, cursor: 3 } });
  });
  await page.route(`**/api/v1/builds/${FIXTURE_IDS.build}/artifacts*`, async (route) => {
    await route.fulfill({
      json: {
        items: [
          {
            id: 'native-trace',
            build_id: FIXTURE_IDS.build,
            attempt_id: FIXTURE_IDS.attempt,
            job_id: 'job-history',
            name: 'codex-run-trace',
            media_type: 'application/x-ndjson',
            output_type: { kind: 'artifact' },
            published_at_unix_ms: 1000,
            sha256: 'a'.repeat(64),
            size_bytes: 512,
          },
        ],
      },
    });
  });
  await page.goto(`/factory/${FIXTURE_IDS.factoryRun}`);
  const history = page.getByRole('region', { name: 'Agent activity', exact: true });
  await expect(history.getByRole('list', { name: 'Agent message history' })).toContainText(
    'Inspecting the project',
  );
  await expect(history.getByRole('status', { name: 'Latest agent message' })).toContainText(
    'Waiting for test discovery',
  );
  await expect(history.getByRole('link', { name: 'Open execution details' })).toHaveAttribute(
    'href',
    `/builds/${FIXTURE_IDS.build}?job_id=job-history`,
  );
  await page.reload();
  await expect(history.getByRole('list', { name: 'Agent message history' })).toContainText(
    'Prepared the tests',
  );
  await history.scrollIntoViewIfNeeded();
  await history.screenshot({ path: '/tmp/octacity-agent-activity.png' });
  await history.getByRole('link', { name: 'Execution archives and artifacts' }).click();
  const archives = page.getByRole('region', { name: 'Published Artifacts', exact: true });
  await expect(archives).toContainText('codex-run-trace');
  await expect(archives).toBeFocused();
  await expect(archives.getByRole('heading', { name: 'Artifacts and reports' })).toBeInViewport();
});

test('keeps the specific environment refusal visible in Run details after reload', async ({
  page,
}) => {
  await installOperatorFixture(page);
  const { runFixture } = await import('../fixtures/factory');
  const original = runFixture();
  const run = {
    ...original,
    state: 'stopped',
    diagnostics: {
      ...original.diagnostics,
      active_node_count: 0,
      current_nodes: [],
      execution_failure: {
        node_attempt_id: 'image-startup',
        node: 'test_on_base',
        build_id: 'image-build',
        rejection: null,
        execution_not_started: true,
        environment_failure: 'image_not_cached',
      },
    },
  };
  await page.route(`**/api/v1/factory-runs/${FIXTURE_IDS.factoryRun}`, async (route) => {
    await route.fulfill({ json: run });
  });
  await page.goto(`/factory/${FIXTURE_IDS.factoryRun}`);
  const cause = page.getByText(/required image is missing or incomplete/i);
  await expect(cause).toBeVisible();
  await expect(page.getByText('Failed step: test_on_base')).toBeVisible();
  await page.reload();
  await expect(cause).toBeVisible();
  await expect(page.getByRole('link', { name: 'Open failed step' })).toHaveAttribute(
    'href',
    /node_attempt_id=image-startup/,
  );
});
