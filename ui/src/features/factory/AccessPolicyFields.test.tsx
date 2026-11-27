// @vitest-environment jsdom
import { QueryClientProvider } from '@tanstack/react-query';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import type { components } from '../../../.generated/api/schema';
import { createConsoleQueryClient } from '../../app/query';
import { AccessPolicyFields } from './AccessPolicyFields';
import { emptyFactoryPermissions } from './emptyFlowDraft';
import { factoryPolicyApi } from './policyApi';

afterEach(cleanup);

it('keeps saved counts while editing, clearing and reentering bytes without selecting an installed ceiling', async () => {
  const installed = emptyFactoryPermissions();
  installed.outputs = {
    kinds: ['result'],
    max_artifact_count: 4096,
    max_artifact_bytes: 8192,
    max_report_count: 4096,
    max_report_bytes: 8192,
  };
  const choices = vi.fn(
    async (): Promise<components['schemas']['FactoryConfigurationChoicePage']> => ({
      items: ['Environment A', 'Environment B'].map((alias) => ({
        alias,
        identity: alias,
        kind: 'permission_ceiling',
        reference: {
          kind: 'immutable',
          reference: { identity: alias, version: 'v1', digest: 'a'.repeat(64) },
        },
        metadata: {
          compatible_choices: [],
          enforcement: [],
          node_kinds: [],
          signal_purposes: [],
          permission_declarations: installed,
        },
      })),
      next_cursor: null,
      total: 2,
    }),
  );
  const api = { ...factoryPolicyApi, choices, validate: vi.fn(), publish: vi.fn() };
  const saved = emptyFactoryPermissions();
  saved.resources.disk_bytes = 123456;
  saved.outputs = {
    kinds: ['result'],
    max_artifact_count: 4,
    max_artifact_bytes: 1024,
    max_report_count: 7,
    max_report_bytes: 512,
  };
  let observed = structuredClone(saved);
  function Harness() {
    const [value, setValue] = useState(observed);
    return (
      <AccessPolicyFields
        project="project"
        api={api}
        value={value}
        onChange={(next) => {
          observed = next;
          setValue(next);
        }}
      />
    );
  }
  const client = createConsoleQueryClient();
  render(
    <QueryClientProvider client={client}>
      <Harness />
    </QueryClientProvider>,
  );
  const environment = screen.getByRole('combobox', { name: 'Installed access ceiling' });
  await userEvent.click(environment);
  await screen.findByRole('option', { name: 'Environment A' });
  await userEvent.keyboard('{Escape}');
  expect(environment.textContent).toContain('Choose an installed ceiling');
  await userEvent.click(screen.getByText('Supported access settings'));
  expect(
    screen.queryAllByRole('spinbutton', { name: /max_artifact_count|max_report_count/ }),
  ).toHaveLength(0);
  const artifacts = screen.getByRole('spinbutton', { name: 'Artifact bytes' });
  fireEvent.change(artifacts, { target: { value: '2048' } });
  expect(observed.outputs.max_artifact_bytes).toBe(2048);
  expect(observed.outputs.max_artifact_count).toBe(4);
  await userEvent.clear(artifacts);
  expect(observed.outputs.max_artifact_bytes).toBe(0);
  expect(observed.outputs.max_artifact_count).toBe(0);
  await userEvent.type(artifacts, '4096');
  expect(observed.outputs.max_artifact_bytes).toBe(4096);
  expect(observed.outputs.max_artifact_count).toBe(4);
  expect(observed.outputs.max_report_count).toBe(7);
  const reports = screen.getByRole('spinbutton', { name: 'Report bytes' });
  await userEvent.clear(reports);
  expect(observed.outputs.max_report_count).toBe(0);
  await userEvent.type(reports, '256');
  expect(observed.outputs.max_report_bytes).toBe(256);
  expect(observed.outputs.max_report_count).toBe(7);
  expect(observed.resources.disk_bytes).toBe(123456);
  expect(saved.outputs.max_artifact_bytes).toBe(1024);
  expect(api.validate).not.toHaveBeenCalled();
  expect(api.publish).not.toHaveBeenCalled();
  client.clear();
});
