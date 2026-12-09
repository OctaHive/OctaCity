// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import { factoryProfileConfigurationFixture } from '../../../tests/fixtures/factoryRoles';
import { PublicationStep } from './PublicationStep';

afterEach(cleanup);

it('preserves verified pull request checks when a publication input path is replaced', async () => {
  const { configuration } = factoryProfileConfigurationFixture();
  const original = configuration.flow.closure.definitions[0]!.nodes[0]!;
  const pointer = (path: string) => ({ value: { mapping: 'pointer', path } });
  const parameters = {
    valid_until: pointer('/verification'),
    review_record: pointer('/decision'),
    review_metadata: pointer('/metadata'),
  };
  const node = {
    ...original,
    action: {
      plugin: { identity: 'publisher', version: 'v1', digest: 'a'.repeat(64) },
      action: 'publish_candidate',
      parameters,
    },
  };
  const onChange = vi.fn();
  function Editor() {
    const [current, setCurrent] = useState<typeof original>(node);
    return (
      <PublicationStep
        node={current}
        choices={[]}
        onChange={(patch) => {
          onChange(patch);
          setCurrent((previous) => ({ ...previous, ...patch }));
        }}
      />
    );
  }
  render(<Editor />);
  const user = userEvent.setup();
  await user.click(screen.getByText('Publication inputs'));
  const checkbox = screen.getByRole('checkbox', {
    name: 'Include verified checks in the pull request',
  });
  if (!(checkbox instanceof HTMLInputElement)) throw new Error('Expected a checkbox input');
  expect(checkbox.checked).toBe(false);
  await user.click(checkbox);
  expect(onChange.mock.lastCall?.[0].action.parameters).toEqual({
    ...parameters,
    include_verified_checks: true,
  });
  const metadata = screen.getByRole('textbox', { name: 'Review metadata input path' });
  await user.clear(metadata);
  await user.type(metadata, '/updated-metadata');
  expect(onChange.mock.lastCall?.[0].action.parameters).toEqual({
    ...parameters,
    review_metadata: pointer('/updated-metadata'),
    include_verified_checks: true,
  });
  expect(
    screen.getByRole('checkbox', { name: 'Include verified checks in the pull request' }),
  ).toHaveProperty('checked', true);
});

it('edits the qualified review decision record without introducing a response expiry', async () => {
  const { configuration } = factoryProfileConfigurationFixture();
  const original = configuration.flow.closure.definitions[0]!.nodes[0]!;
  const onChange = vi.fn();
  render(
    <PublicationStep
      node={{
        ...original,
        action: {
          plugin: { identity: 'publisher', version: 'v1', digest: 'a'.repeat(64) },
          action: 'publish_candidate',
          parameters: { review_record: { value: { mapping: 'pointer', path: '/decision' } } },
        },
      }}
      choices={[]}
      onChange={onChange}
    />,
  );
  await userEvent.click(screen.getByText('Publication inputs'));
  const field = screen.getByRole('textbox', { name: 'Review decision record input path' });
  expect(screen.getByDisplayValue('/decision')).toBe(field);
  await userEvent.clear(field);
  expect(onChange.mock.lastCall?.[0].action.parameters.review_record).toBeUndefined();
  expect(onChange.mock.lastCall?.[0].action.parameters.review_valid_until).toBeUndefined();
});

it('keeps the Issue card when a compatible publication target replaces the current target', async () => {
  const { configuration } = factoryProfileConfigurationFixture();
  const original = configuration.flow.closure.definitions[0]!.nodes[0]!;
  const plugin = { identity: 'publisher', version: 'v1', digest: 'a'.repeat(64) };
  const target = { ...plugin, identity: 'first-target' };
  const outcome = { ...original.outcomes[0]!, kind: 'success' as const };
  const issuePresentation = { kind: 'publication_v1' as const, slot: 'delivery' };
  const receipt = { reference: outcome.schema, shape: { type: 'boolean' as const } };
  const current = {
    plugin,
    target,
    outcome,
    receipt_schema: receipt,
    review_url: true,
    permissions: original.permissions,
  };
  const replacement = { ...current, target: { ...target, identity: 'second-target' } };
  const onChange = vi.fn();
  render(
    <PublicationStep
      node={{
        ...original,
        action: { plugin, action: 'publish_candidate', parameters: { target } },
        outcomes: [{ ...outcome, issue_presentation: issuePresentation }],
      }}
      choices={[current, replacement]}
      onChange={onChange}
    />,
  );
  await userEvent.click(screen.getByRole('combobox', { name: 'Publication target' }));
  await userEvent.click(screen.getByRole('option', { name: 'second-target · v1' }));
  await userEvent.click(screen.getByRole('button', { name: 'Use publication target' }));
  expect(onChange.mock.lastCall?.[0].outcomes).toEqual([
    { ...outcome, issue_presentation: issuePresentation },
  ]);
});

it('routes publication conflicts and rejections to configured failure outcomes', async () => {
  const { configuration } = factoryProfileConfigurationFixture();
  const original = configuration.flow.closure.definitions[0]!.nodes[0]!;
  const plugin = { identity: 'publisher', version: 'v1', digest: 'a'.repeat(64) };
  const target = { ...plugin, identity: 'review-target' };
  const success = { ...original.outcomes[0]!, key: 'published', kind: 'success' as const };
  const node = {
    ...original,
    action: { plugin, action: 'publish_candidate', parameters: { target } },
    outcomes: [
      success,
      { ...success, key: 'conflict', kind: 'failure' as const },
      { ...success, key: 'blocked', kind: 'failure' as const },
    ],
  };
  const onChange = vi.fn();
  render(<PublicationStep node={node} choices={[]} onChange={onChange} />);
  await userEvent.click(screen.getByText('Publication inputs'));
  await userEvent.click(screen.getByRole('combobox', { name: 'On publication conflict' }));
  expect(screen.queryByRole('option', { name: 'published' })).toBeNull();
  await userEvent.click(screen.getByRole('option', { name: 'conflict' }));
  expect(onChange.mock.lastCall?.[0].action.parameters).toEqual({
    target,
    conflict_outcome: 'conflict',
  });
  await userEvent.click(screen.getByRole('combobox', { name: 'On publication rejection' }));
  await userEvent.click(screen.getByRole('option', { name: 'blocked' }));
  expect(onChange.mock.lastCall?.[0].action.parameters).toEqual({
    target,
    rejected_outcome: 'blocked',
  });
});
