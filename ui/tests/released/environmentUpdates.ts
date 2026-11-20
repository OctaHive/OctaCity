import { execFile } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { expect, type Page, type Request, type TestInfo } from '@playwright/test';
import type { components } from '../../.generated/api/schema';
import { choose, t } from './manualAuthoringControls';
import { publish, read } from './issue-delivery-authoring-controls';
import { retainJsonEvidence } from './retainedEvidence';

type Command = components['schemas']['FactoryAuthoringCapabilities']['commands'][number];

/** Only the normal installation owner changes technical fixtures; HTTP mutations stay in UI. */
export async function updateTooling(
  page: Page,
  project: string,
  change: 'compatible' | 'incompatible',
  info: TestInfo,
) {
  const root = process.env.OCTACITY_RELEASE_STAND_ROOT;
  const compose = process.env.OCTACITY_RELEASE_COMPOSE_PROJECT;
  expect(root, 'the disposable stand driver must supply its own root').toBeTruthy();
  expect(compose).toBeTruthy();
  const result = await promisify(execFile)(
    'python3',
    [
      fileURLToPath(new URL('../../../tools/tests/test_factory_stand_native.py', import.meta.url)),
      '--root',
      root!,
      '--project',
      project,
      '--compose-project',
      compose!,
      '--tooling-update',
      change,
    ],
    { timeout: 180_000, maxBuffer: 4 * 1024 * 1024 },
  );
  await retainJsonEvidence(info, `installation-${change}`, result);
  const capabilities: components['schemas']['FactoryAuthoringCapabilities'] = await read(
    page,
    project,
    'factory-authoring-capabilities',
  );
  return capabilities.commands;
}

/** Observe the journal before opening its UI; an already open page is a bounded read. */
export async function waitForProfile(page: Page, run: string, node: string) {
  await expect
    .poll(
      async () => {
        const response = await page.request.get(
          `/api/v1/factory-runs/${run}/profile-selections?limit=100`,
        );
        expect(response.ok()).toBe(true);
        const records: components['schemas']['FactoryDiagnosticPage']['items'] = (
          await response.json()
        ).items;
        return records.some(
          (item) =>
            item.kind === 'profile_selection' &&
            item.record.node === node &&
            !item.record.profile &&
            !item.record.superseded &&
            item.record.eligible_candidates.length > 0,
        );
      },
      { timeout: 120_000 },
    )
    .toBe(true);
  await page.goto(`/factory/${run}`);
  await expect(
    page.getByRole('group', { name: t('factory.pendingProfile', { node }), exact: true }),
  ).toBeVisible();
}

/** A manual Profile choice defers the whole verification branch across server restart. */
export async function chooseWaitingProfile(page: Page, run: string, node: string) {
  await waitForProfile(page, run, node);
  const review = page.getByRole('button', { name: t('factory.reviewProfileChoice'), exact: true });
  await expect(review).toBeVisible({ timeout: 60_000 });
  await review.click();
  await confirmRunCommand(page);
}

export async function cancelQualificationRun(page: Page, run: string) {
  await page.goto(`/factory/${run}`);
  await page.getByRole('button', { name: t('factory.requestCancellation'), exact: true }).click();
  await confirmRunCommand(page);
  await expect
    .poll(async () => (await runDetails(page, run)).state, { timeout: 90_000 })
    .toBe('cancelled');
}

async function confirmRunCommand(page: Page) {
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: t('factory.confirmCommand'), exact: true }).click();
  await expect(dialog.getByRole('button', { name: t('common.close'), exact: true })).toBeVisible();
  await dialog.getByRole('button', { name: t('common.close'), exact: true }).click();
}

async function runDetails(page: Page, run: string) {
  const response = await page.request.get(`/api/v1/factory-runs/${run}`);
  expect(response.ok()).toBe(true);
  return response.json();
}

export async function commandCall(page: Page, run: string, node: string, command: Command) {
  let call: components['schemas']['FactoryDiagnosticPage']['items'][number] | undefined;
  await expect
    .poll(
      async () => {
        const response = await page.request.get(`/api/v1/factory-runs/${run}/calls?limit=100`);
        expect(response.ok()).toBe(true);
        const records: components['schemas']['FactoryDiagnosticPage']['items'][number][] = (
          await response.json()
        ).items;
        call = records.find((item) => item.kind === 'call' && item.record.node.node_key === node);
        return call;
      },
      { timeout: 240_000 },
    )
    .toBeTruthy();
  expect(call).toMatchObject({
    kind: 'call',
    record: {
      profile: {
        tool: command.execution.tool,
        plugin: command.execution.plugin,
        model_or_tool: command.execution.model_or_tool,
        task_digest: command.execution.task_digest,
        build_configuration: command.execution.build_configuration,
      },
    },
  });
  return call;
}

/** An incompatible transition is a reviewed draft followed by two ordinary publications. */
export async function adoptTooling(
  page: Page,
  project: string,
  configuration: components['schemas']['FactoryConfigurationDetails'],
  issue: string,
  info: TestInfo,
) {
  const reference = configuration.configuration.reference;
  const root = configuration.configuration.flow.closure.root;
  const beforeRuns = await read(page, project, 'factory-runs?limit=100');
  const beforeIssue = await read(page, project, `issues/${issue}`);
  await page.goto(`/factory?project_id=${project}&flow_definition_id=${root.id}`);
  await page.getByRole('button', { name: t('factory.editFlow'), exact: true }).click();
  const mutations: string[] = [];
  const observe = (request: Request) => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith('/api/v1/') && request.method() !== 'GET') mutations.push(path);
  };
  page.on('request', observe);
  const open = async () => {
    await page.getByRole('button', { name: t('factory.updateDependencies'), exact: true }).click();
    const dialog = page.getByRole('dialog', { name: t('factory.updateDependencies'), exact: true });
    // Both ordinary verifier nodes change policy; model settings and Issue inputs do not.
    await expect(
      dialog.getByRole('heading', { name: /delivery-(baseline|candidate)-/ }),
    ).toHaveCount(2);
    await expect(
      dialog.getByRole('button', { name: t('factory.applyToDraft'), exact: true }),
    ).toBeEnabled();
    return dialog;
  };
  await open();
  await page.keyboard.press('Escape');
  const dialog = await open();
  await dialog.getByRole('button', { name: t('factory.applyToDraft'), exact: true }).click();
  await expect(dialog).toHaveCount(0);
  page.off('request', observe);
  expect(mutations.every((path) => path.endsWith('/factory-execution-bindings/resolve'))).toBe(
    true,
  );
  const afterRuns = await read(page, project, 'factory-runs?limit=100');
  const ids = (items: { id: string }[]) => items.map((item) => item.id).sort();
  expect(ids(afterRuns.items)).toEqual(ids(beforeRuns.items));
  expect(await read(page, project, `issues/${issue}`)).toEqual(beforeIssue);
  const current = await page.request.get(
    `/api/v1/factory-configurations/${reference.id}/versions/${reference.version}`,
  );
  expect(await current.json()).toEqual(configuration);
  await retainJsonEvidence(info, 'dependency-preview', { mutations, beforeIssue, beforeRuns });
  await publish(page, { updating: true });
  await page.goto(`/factory?project_id=${project}&configuration_id=${reference.id}`);
  await page.getByRole('button', { name: t('factory.editConfiguration'), exact: true }).click();
  const draft = page.getByRole('group', { name: t('factory.configurationDraft'), exact: true });
  await choose(page, draft, t('factory.rootFlow'), 'UI Delivery · v2');
  await publish(page, { updating: true });
  const after = await page.request.get(`/api/v1/factory-configurations/${reference.id}/versions/2`);
  expect(after.ok(), await after.text()).toBe(true);
  const adopted = await after.json();
  expect(adopted.configuration.flow.closure.root).toMatchObject({ id: root.id, version: 2 });
  expect(adopted.configuration.flow.issue_snapshot).toEqual(
    configuration.configuration.flow.issue_snapshot,
  );
  const afterIssue = await read(page, project, `issues/${issue}`);
  expect(afterIssue.classification).toEqual(beforeIssue.classification);
  expect(afterIssue.planning).toEqual(beforeIssue.planning);
  expect(afterIssue.content).toEqual(beforeIssue.content);
  await retainJsonEvidence(info, 'dependency-publication', adopted);
}
