// @vitest-environment jsdom
import { QueryClientProvider } from '@tanstack/react-query';
import { cleanup, render, screen, within, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import {
  factoryProfileConfigurationFixture,
  factoryRoleFixture,
} from '../../../tests/fixtures/factoryRoles';
import { factoryIssueFieldsFixture } from '../../../tests/fixtures/factoryIssueFields';
import { createConsoleQueryClient } from '../../app/query';
import { factoryApi } from './api';
import { factoryRolesApi } from './roleApi';
import { PipelineDependencies } from './PipelineDependencies';

afterEach(cleanup);

async function openDuplicateReview(partial = false) {
  const { choice } = factoryRoleFixture();
  choice.budget.max_elapsed_millis = 900000;
  const flow = factoryProfileConfigurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const node = root.nodes[0]!;
  node.budget.max_elapsed_millis = 900000;
  const short = node.profile_selection!.candidates.default!;
  short.profile.definition.budget.max_elapsed_millis = 300000;
  const previous = { identity: 'test-author', major: 1, digest: 'a'.repeat(64) };
  const current = { ...previous, major: 2, digest: 'b'.repeat(64) };
  short.build.execution_contract = previous;
  const long = structuredClone(short);
  long.profile.reference = {
    ...long.profile.reference,
    id: '62000000-0000-4000-8000-000000000002',
    digest: 'c'.repeat(64),
  };
  long.profile.definition.name = 'Long profile';
  long.profile.definition.budget.max_elapsed_millis = 900000;
  long.build.execution_contract = partial ? current : previous;
  node.profile_selection!.candidates.long = long;
  const replacement = structuredClone(short.profile);
  replacement.reference = {
    ...replacement.reference,
    id: '62000000-0000-4000-8000-000000000003',
    digest: 'd'.repeat(64),
  };
  replacement.definition.name = 'Short replacement';
  const profiles = [long.profile, replacement];
  const draft = { root, limits: flow.limits, data_schemas: flow.data_schemas };
  const before = structuredClone(draft);
  const roles = {
    ...factoryRolesApi,
    listCapabilities: vi.fn(async () => ({
      items: [{ ...choice, execution_contract: current }],
      total: 1,
      next_cursor: null,
    })),
    listProfiles: vi.fn(async () => ({
      items: profiles.map((profile) => ({
        reference: profile.reference,
        role: profile.role,
        name: profile.definition.name,
        toolchain: profile.definition.toolchain,
        template: null,
      })),
      total: profiles.length,
      next_cursor: null,
    })),
    getProfile: vi.fn(async (_project: string, id: string) =>
      profiles.find((profile) => profile.reference.id === id)!,
    ),
    resolveExecutionBinding: vi.fn(
      async (_project: string, request: { profile: { id: string } }) =>
        request.profile.id === short.profile.reference.id
          ? { build: null, incompatibility: 'profile_incompatible' as const }
          : { build: { ...short.build, execution_contract: current }, incompatibility: null },
    ),
  };
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () => factoryIssueFieldsFixture()),
  };
  const onChange = vi.fn();
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <PipelineDependencies
        value={draft}
        services={{ api, projectId: short.profile.reference.project_id }}
        roles={{ api: roles, projectId: short.profile.reference.project_id }}
        disabled={false}
        onChange={onChange}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  const initialLong = await within(dialog).findByRole('button', { name: 'Long profile · v1' });
  await waitFor(() => expect(initialLong).toHaveProperty('disabled', false));
  expect(within(dialog).getByRole('button', { name: 'Short replacement · v1' })).toHaveProperty(
    'disabled',
    false,
  );
  await user.click(initialLong);
  const alerts = await within(dialog).findAllByRole('alert');
  const shortSection = alerts.find((alert) =>
    alert.textContent?.includes(' · default · '),
  )!.parentElement!;
  const longSection = alerts.find((alert) =>
    alert.textContent?.includes(' · long · '),
  )!.parentElement!;
  expect(within(dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
    'disabled',
    true,
  );
  return { user, dialog, shortSection, longSection, onChange, draft, before, replacement, long };
}

it('recovers a cheaper alternative after selecting a duplicate longer profile', async () => {
  const f = await openDuplicateReview();
  const shortChoice = await within(f.shortSection).findByRole('button', {
    name: 'Short replacement · v1',
  });
  await waitFor(() => expect(shortChoice).toHaveProperty('disabled', false));
  await f.user.click(shortChoice);
  await waitFor(() =>
    expect(within(f.dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
      'disabled',
      false,
    ),
  );
  await f.user.click(within(f.dialog).getByRole('button', { name: 'Apply to draft' }));
  const applied = f.onChange.mock.calls[0]![0];
  expect(applied.root.nodes[0].profile_selection.candidates.default.profile).toEqual(f.replacement);
  expect(applied.root.nodes[0].profile_selection.candidates.long.profile).toEqual(f.long.profile);
  expect(applied.root.nodes[0].budget.max_elapsed_millis).toBe(900000);
  expect(f.draft).toEqual(f.before);
});

it('keeps the unaffected candidate read-only while resolving a partial-update conflict', async () => {
  const f = await openDuplicateReview(true);
  expect(within(f.longSection).queryByRole('group')).toBeNull();
  expect(within(f.longSection).queryByRole('button')).toBeNull();
  const shortChoice = await within(f.shortSection).findByRole('button', {
    name: 'Short replacement · v1',
  });
  await waitFor(() => expect(shortChoice).toHaveProperty('disabled', false));
  await f.user.click(shortChoice);
  await waitFor(() =>
    expect(within(f.dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
      'disabled',
      false,
    ),
  );
  await f.user.click(within(f.dialog).getByRole('button', { name: 'Apply to draft' }));
  expect(f.onChange).toHaveBeenCalledTimes(1);
  const applied = f.onChange.mock.calls[0]![0];
  const selection = applied.root.nodes[0].profile_selection;
  expect(selection.candidates.default.profile).toEqual(f.replacement);
  expect(selection.candidates.long).toEqual(f.long);
  expect(Object.keys(selection.candidates)).toEqual(['default', 'long']);
  expect(selection.policy).toEqual(f.before.root.nodes[0]!.profile_selection!.policy);
  expect(f.draft).toEqual(f.before);
});
