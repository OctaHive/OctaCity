import { expect, test } from '@playwright/test';
import { installOperatorFixture, FIXTURE_IDS } from './operatorFixture';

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
