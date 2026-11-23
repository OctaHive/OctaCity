// @vitest-environment jsdom
import { QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import type { components } from '../../../.generated/api/schema';
import {
  factoryProfileConfigurationFixture,
  factoryRoleFixture,
} from '../../../tests/fixtures/factoryRoles';
import { createConsoleQueryClient } from '../../app/query';
import { PresentationProvider } from '../../app/presentation/PresentationProvider';
import { DEFAULT_PREFERENCES } from '../../app/presentation/preferences';
import { ProfileCandidatePicker } from './ProfileCandidatePicker';
import { factoryRolesApi } from './roleApi';
import type { ProfileExecutionTarget } from './ProfileExecutionOption';

type S = components['schemas'];
afterEach(cleanup);

function fixture(language: 'en' | 'ru' = 'en') {
  const { profile } = factoryRoleFixture();
  const binding =
    factoryProfileConfigurationFixture().configuration.flow.closure.definitions[0]!.nodes[0]!
      .profile_selection!.candidates.default!.build;
  const target: ProfileExecutionTarget = {
    capability: 'new-runtime',
    resultOutcome: 'observed',
    contract: { identity: 'analysis-runtime', major: 2, digest: 'b'.repeat(64) },
  };
  const build = { ...binding, execution_contract: target.contract };
  const api = {
    ...factoryRolesApi,
    listProfiles: vi.fn(async () => ({
      items: [
        {
          name: profile.definition.name,
          reference: profile.reference,
          role: profile.role,
          toolchain: profile.definition.toolchain,
          template: null,
        },
      ],
      total: 1,
      next_cursor: null,
    })),
    getProfile: vi.fn(async () => profile),
    resolveExecutionBinding: vi
      .fn<typeof factoryRolesApi.resolveExecutionBinding>()
      .mockResolvedValue({ build, incompatibility: null }),
  };
  const onSelect = vi.fn();
  const client = createConsoleQueryClient();
  const storage = {
    getItem: () => JSON.stringify({ ...DEFAULT_PREFERENCES, language }),
    setItem: vi.fn(),
  };
  const element = (executionTarget = target) => (
    <QueryClientProvider client={client}>
      <PresentationProvider storage={storage}>
        <ProfileCandidatePicker
          services={{ api, projectId: profile.reference.project_id }}
          requiredRole={profile.role}
          executionTarget={executionTarget}
          onSelect={onSelect}
        />
      </PresentationProvider>
    </QueryClientProvider>
  );
  return { api, onSelect, element, target, build };
}

it.each(['en', 'ru'] as const)(
  'keeps unchecked profiles disabled and distinguishes a failed check from incompatibility in %s',
  async (language) => {
    const f = fixture(language);
    let reject!: (reason: Error) => void;
    f.api.resolveExecutionBinding.mockImplementationOnce(
      () =>
        new Promise((_, failure) => {
          reject = failure;
        }),
    );
    render(f.element());
    const option = await screen.findByRole('button', { name: 'default · v1' });
    expect(option).toHaveProperty('disabled', true);
    expect(
      await screen.findByText(
        language === 'ru' ? 'Проверяется совместимость…' : 'Checking compatibility…',
      ),
    ).toBeTruthy();
    await act(async () => reject(new Error('offline')));
    const error = await screen.findByRole('alert');
    expect(error.textContent).toContain(
      language === 'ru'
        ? 'Не удалось проверить совместимость'
        : 'Compatibility could not be checked',
    );
    expect(screen.queryByText(language === 'ru' ? 'Несовместим' : 'Incompatible')).toBeNull();
    expect(option).toHaveProperty('disabled', true);
    expect(f.onSelect).not.toHaveBeenCalled();
    const user = userEvent.setup();
    await user.click(
      within(error).getByRole('button', { name: language === 'ru' ? 'Повторить' : 'Retry' }),
    );
    await screen.findByText(
      language === 'ru'
        ? 'Совместим с выбранным контрактом'
        : 'Compatible with the selected contract',
    );
    expect(option).toHaveProperty('disabled', false);
    expect(f.onSelect).not.toHaveBeenCalled();
    await user.click(option);
    expect(f.onSelect).toHaveBeenCalledTimes(1);
  },
);

it('ignores a delayed result for a previous target and rejects a different returned contract', async () => {
  const f = fixture();
  let oldResult!: (value: S['FactoryExecutionBindingResolution']) => void;
  let newResult!: (value: S['FactoryExecutionBindingResolution']) => void;
  f.api.resolveExecutionBinding
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          oldResult = resolve;
        }),
    )
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          newResult = resolve;
        }),
    );
  const view = render(f.element());
  const option = await screen.findByRole('button', { name: 'default · v1' });
  await screen.findByText('Checking compatibility…');
  const changed = { ...f.target, contract: { ...f.target.contract, digest: 'c'.repeat(64) } };
  view.rerender(f.element(changed));
  await act(async () => {
    oldResult({ build: f.build, incompatibility: null });
  });
  expect(option).toHaveProperty('disabled', true);
  expect(screen.getByText('Checking compatibility…')).toBeTruthy();
  await act(async () => {
    newResult({ build: f.build, incompatibility: null });
  });
  await screen.findByText(
    'The installation changed. Close this preview and review the current dependencies again.',
  );
  expect(option).toHaveProperty('disabled', true);
  expect(screen.queryByText('Compatible with the selected contract')).toBeNull();
  expect(f.onSelect).not.toHaveBeenCalled();
});

it('explains an unavailable executor without allowing profile adoption', async () => {
  const f = fixture();
  f.api.resolveExecutionBinding.mockResolvedValue({
    build: null,
    incompatibility: 'build_unavailable',
  });
  render(f.element());
  await screen.findByText(
    'No compatible installed executor. Configure the Project runtime or choose another profile.',
  );
  expect(screen.getByRole('button', { name: 'default · v1' })).toHaveProperty('disabled', true);
  expect(f.onSelect).not.toHaveBeenCalled();
});

it('disables a five-minute profile for a fifteen-minute step even when its runtime contract matches', async () => {
  const f = fixture();
  const profile = await f.api.getProfile();
  profile.definition.budget.max_elapsed_millis = 300000;
  render(f.element({ ...f.target, minimumElapsedMillis: 900000 }));
  const option = await screen.findByRole('button', { name: 'default · v1' });
  expect(
    await screen.findByText('Profile time limit: 300 s; this step requires 900 s.'),
  ).toBeTruthy();
  expect(option).toHaveProperty('disabled', true);
  expect(f.onSelect).not.toHaveBeenCalled();
});
