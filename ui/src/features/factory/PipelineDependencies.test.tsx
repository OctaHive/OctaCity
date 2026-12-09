// @vitest-environment jsdom
import { QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, render, screen, within, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import type { components } from '../../../.generated/api/schema';
import {
  factoryProfileConfigurationFixture,
  factoryRoleFixture,
} from '../../../tests/fixtures/factoryRoles';
import { factoryRolesApi } from './roleApi';
import { configurationFixture } from '../../../tests/fixtures/factory';
import { factoryIssueFieldsFixture } from '../../../tests/fixtures/factoryIssueFields';
import { createConsoleQueryClient } from '../../app/query';
import { projectDocumentsApi } from '../../api/projectDocuments';
import { factoryApi } from './api';
import { FlowGraphEditor } from './FlowGraphEditor';
import { dependencyGroups, prepareDependencies } from './dependencyUpdates';

type S = components['schemas'];
afterEach(cleanup);

function commandFixture() {
  const flow = configurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const old = { identity: 'repository-checks', major: 1, digest: '1'.repeat(64) };
  const current = { ...old, major: 2, digest: '2'.repeat(64) };
  const ref = { identity: 'checks-tool', version: 'v1', digest: '3'.repeat(64) };
  const schema = flow.data_schemas[0]!;
  const command: S['FactoryCommandAuthoringContract'] = {
    alias: 'Repository checks',
    execution: {
      execution_contract: current,
      build_configuration: configurationFixture().configuration.reference,
      plugin: ref,
      tool: ref,
      model_or_tool: ref,
      task_digest: '4'.repeat(64),
      result_output: 'checks.json',
      result_output_kind: 'report',
    },
    output_definition: schema,
    permissions: { ...structuredClone(root.nodes[0]!.permissions), network_hosts: ['ci.example'] },
  };
  const sample = root.nodes[0]!;
  root.entry = 'verify';
  root.nodes = [
    {
      ...sample,
      key: 'verify',
      kind: 'build_command',
      profile_selection: null,
      build: {
        ...command.execution,
        execution_contract: old,
        task_digest: '5'.repeat(64),
        result_outcome: 'checked',
      },
      outcomes: [{ key: 'checked', kind: 'success', schema: schema.reference }],
    },
  ];
  root.terminals = [{ key: 'finished', schema: schema.reference }];
  root.transitions = [
    {
      predecessor: 'verify',
      outcome: 'checked',
      target: { kind: 'terminal', key: 'finished' },
      max_repeats: 0,
      exhausted_terminal: null,
    },
  ];
  const draft: S['FactoryFlowDefinitionDraft'] = {
    root,
    limits: flow.limits,
    data_schemas: flow.data_schemas,
  };
  return { draft, command, old, current };
}

it('preserves authored disk and time limits when applying an updated command dependency', async () => {
  const { draft, command } = commandFixture();
  const node = draft.root.nodes[0]!;
  node.budget.max_elapsed_millis = 240000;
  node.budget.max_output_bytes = 1024;
  node.permissions.outputs.max_artifact_bytes = 1024;
  node.permissions.outputs.max_report_bytes = 2048;
  node.permissions.resources.elapsed_millis = 210000;
  node.permissions.resources.disk_bytes = 1024 ** 3;
  draft.root.execution.budget.max_elapsed_millis = 250000;
  draft.root.execution.permissions.resources.elapsed_millis = 220000;
  draft.root.execution.permissions.resources.disk_bytes = 2 * 1024 ** 3;
  draft.limits.budget.max_elapsed_millis = 260000;
  draft.limits.permissions.resources.elapsed_millis = 230000;
  draft.limits.permissions.resources.disk_bytes = 3 * 1024 ** 3;
  command.permissions!.resources.elapsed_millis = 420000;
  command.permissions!.resources.disk_bytes = 4 * 1024 ** 3;
  command.permissions!.outputs.max_artifact_bytes = 2048;
  command.permissions!.outputs.max_report_bytes = 4096;
  const [group] = dependencyGroups(draft, [command], []);
  const { draft: updated, problems } = await prepareDependencies(
    draft,
    [{ group: group!, target: group!.targets[0]! }],
    undefined,
    new AbortController().signal,
  );
  expect(problems).toEqual([]);
  expect(updated.root.nodes[0]!.build!.execution_contract).toEqual(
    command.execution.execution_contract,
  );
  expect(updated.root.nodes[0]!.build!.execution_permissions).toBeUndefined();
  expect(updated.root.nodes[0]!.budget.max_elapsed_millis).toBe(240000);
  expect(updated.root.nodes[0]!.budget.max_output_bytes).toBe(6144);
  expect(updated.root.nodes[0]!.permissions.resources.elapsed_millis).toBe(210000);
  expect(updated.root.nodes[0]!.permissions.resources.disk_bytes).toBe(1024 ** 3);
  expect(updated.root.execution.budget.max_elapsed_millis).toBe(250000);
  expect(updated.root.execution.permissions.resources.elapsed_millis).toBe(220000);
  expect(updated.root.execution.permissions.resources.disk_bytes).toBe(2 * 1024 ** 3);
  expect(updated.limits.budget.max_elapsed_millis).toBe(260000);
  expect(updated.limits.permissions.resources.elapsed_millis).toBe(230000);
  expect(updated.limits.permissions.resources.disk_bytes).toBe(3 * 1024 ** 3);
});

it('previews one incompatible contract and applies it atomically to the ordinary draft without publication', async () => {
  const { draft, command } = commandFixture();
  const original = structuredClone(draft);
  let observed = draft;
  const onChange = vi.fn();
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () => ({
      ...factoryIssueFieldsFixture(),
      commands: [command],
    })),
  };
  function Harness() {
    const [value, setValue] = useState(draft);
    return (
      <FlowGraphEditor
        value={value}
        choices={[]}
        subflows={[]}
        authoring={{ api, projectId: 'project' }}
        onChange={(next) => {
          observed = next;
          onChange(next);
          setValue(next);
        }}
      />
    );
  }
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <Harness />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  expect(await within(dialog).findByText('repository-checks · v1 → v2')).toBeTruthy();
  expect(within(dialog).getByText('verify', { exact: true })).toBeTruthy();
  expect(within(dialog).getByText('Pipeline limits')).toBeTruthy();
  expect(observed).toEqual(original);
  expect(onChange).not.toHaveBeenCalled();
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  expect(onChange).toHaveBeenCalledTimes(1);
  expect(observed.root.nodes[0]!.build!.execution_contract).toEqual(
    command.execution.execution_contract,
  );
  expect(observed.root.nodes[0]!.permissions.network_hosts).toContain('ci.example');
  expect(observed.root.execution.permissions.network_hosts).toContain('ci.example');
  expect(observed.limits.permissions.network_hosts).toContain('ci.example');
  expect(observed.root.transitions).toEqual(original.root.transitions);
  expect(observed.root.nodes[0]!.task).toEqual(original.root.nodes[0]!.task);
});

it.each([
  { alreadyCurrent: false, staleAt: 'all' },
  { alreadyCurrent: true, staleAt: 'all' },
  { alreadyCurrent: true, staleAt: 'execution' },
  { alreadyCurrent: true, staleAt: 'admission' },
  { alreadyCurrent: true, staleAt: 'enclosing' },
])(
  'retires the previous auxiliary codex grant through dependency review (already current=$alreadyCurrent, stale at=$staleAt)',
  async ({ alreadyCurrent, staleAt }) => {
    const { draft, command } = commandFixture();
    const oldCodex = { identity: 'codex', version: '0.9.0', digest: '9'.repeat(64) };
    const codex = { ...oldCodex, version: '0.10.0', digest: 'a'.repeat(64) };
    const independent = { identity: 'custom-checks', version: 'v1', digest: 'b'.repeat(64) };
    const shell = { identity: 'shell', version: '0.10.0', digest: 'c'.repeat(64) };
    command.execution.plugin = shell;
    command.permissions!.plugins = [shell, codex];
    draft.root.nodes[0]!.build!.plugin = shell;
    if (alreadyCurrent)
      draft.root.nodes[0]!.build!.execution_contract = command.execution.execution_contract!;
    if (alreadyCurrent) {
      command.permissions!.network_hosts = ['installed.example'];
      command.permissions!.secret_profiles = ['installed-model'];
      command.permissions!.mounts = [{ root: '/workspace/source', mode: 'read_write' }];
      command.permissions!.resources.cpu_millis = 2000;
    }
    for (const [scope, request] of [
      ['step', draft.root.nodes[0]!.permissions],
      ['execution', draft.root.execution.permissions],
      ['admission', draft.limits.permissions],
    ] as const) {
      const stale =
        staleAt === 'all' || staleAt === scope || (staleAt === 'enclosing' && scope !== 'step');
      request.plugins = [
        shell,
        ...(stale ? [oldCodex] : scope === 'step' ? [codex] : []),
        independent,
      ];
      request.network_hosts = ['operator.example'];
      request.mounts = [{ root: '/workspace/source/ui', mode: 'read_only' }];
    }
    const original = structuredClone(draft);
    const onChange = vi.fn<(next: S['FactoryFlowDefinitionDraft']) => void>();
    const api = {
      ...factoryApi,
      getAuthoringCapabilities: vi.fn(async () => ({
        ...factoryIssueFieldsFixture(),
        commands: [command],
      })),
    };
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <FlowGraphEditor
          value={draft}
          choices={[]}
          subflows={[]}
          authoring={{ api, projectId: 'project' }}
          onChange={onChange}
        />
      </QueryClientProvider>,
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
    const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
    const apply = within(dialog).getByRole('button', { name: 'Apply to draft' });
    await waitFor(() => expect(apply).toHaveProperty('disabled', false));
    expect(onChange).not.toHaveBeenCalled();
    expect(draft).toEqual(original);
    await user.click(apply);
    expect(onChange).toHaveBeenCalledTimes(1);
    const result = onChange.mock.calls[0]![0];
    for (const [index, request] of [
      result.root.nodes[0]!.permissions,
      result.root.execution.permissions,
      result.limits.permissions,
    ].entries()) {
      const before = [
        original.root.nodes[0]!.permissions,
        original.root.execution.permissions,
        original.limits.permissions,
      ][index]!;
      const expectedPlugins = before.plugins.some((plugin) => plugin.digest === oldCodex.digest)
        ? [shell, codex, independent]
        : before.plugins;
      expect(request.plugins).not.toContainEqual(oldCodex);
      expect(request.plugins).toEqual(expect.arrayContaining(expectedPlugins));
      expect(request.plugins).toHaveLength(expectedPlugins.length);
      expect(request.plugins).toContainEqual(shell);
      expect(request.plugins).toContainEqual(independent);
      expect(request.network_hosts).toContain('operator.example');
      expect(request.mounts).toEqual([{ root: '/workspace/source/ui', mode: 'read_only' }]);
      if (alreadyCurrent) {
        expect(request).toEqual({ ...before, plugins: expect.arrayContaining(expectedPlugins) });
        expect(request.network_hosts).toEqual(['operator.example']);
        expect(request.secret_profiles).toEqual(
          original.root.nodes[0]!.permissions.secret_profiles,
        );
        expect(request.resources.cpu_millis).toBe(
          original.root.nodes[0]!.permissions.resources.cpu_millis,
        );
      }
    }
    expect(result.root.nodes[0]!.build!.execution_contract).toEqual(
      command.execution.execution_contract,
    );
    expect(draft).toEqual(original);
  },
);

it.each([
  { narrowed: false, residue: false },
  { narrowed: true, residue: false },
  { narrowed: true, residue: true },
])(
  'preserves sibling command grants and narrowed requests (narrowed=$narrowed, step residue=$residue)',
  async ({ narrowed, residue }) => {
    const { draft, command } = commandFixture();
    const shell = { identity: 'shell', version: '0.10.0', digest: 'c'.repeat(64) };
    const codex = { identity: 'codex', version: '0.10.0', digest: 'a'.repeat(64) };
    const siblingCodex = { identity: 'codex', version: '0.11.0', digest: 'b'.repeat(64) };
    command.execution.plugin = shell;
    command.permissions!.plugins = [shell, codex];
    const node = draft.root.nodes[0]!;
    node.build = { ...node.build!, ...command.execution };
    node.permissions.plugins = [shell, codex];
    const sibling = structuredClone(node);
    sibling.key = 'sibling';
    sibling.build!.execution_contract = {
      identity: 'sibling-checks',
      major: 1,
      digest: 'd'.repeat(64),
    };
    sibling.permissions.plugins = [shell, siblingCodex];
    draft.root.nodes.push(sibling);
    const siblingCommand = structuredClone(command);
    siblingCommand.alias = 'Sibling checks';
    siblingCommand.execution = { ...siblingCommand.execution, ...sibling.build };
    siblingCommand.permissions!.plugins = [shell, siblingCodex];
    for (const request of [draft.root.execution.permissions, draft.limits.permissions])
      request.plugins = narrowed ? [shell, siblingCodex] : [shell, codex, siblingCodex];
    if (residue) node.permissions.plugins.push(siblingCodex);
    const original = structuredClone(draft);
    const onChange = vi.fn<(next: S['FactoryFlowDefinitionDraft']) => void>();
    const api = {
      ...factoryApi,
      getAuthoringCapabilities: vi.fn(async () => ({
        ...factoryIssueFieldsFixture(),
        commands: [command, siblingCommand],
      })),
    };
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <FlowGraphEditor
          value={draft}
          choices={[]}
          subflows={[]}
          authoring={{ api, projectId: 'project' }}
          onChange={onChange}
        />
      </QueryClientProvider>,
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
    const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
    const apply = within(dialog).getByRole('button', { name: 'Apply to draft' });
    if (residue) {
      await waitFor(() => expect(apply).toHaveProperty('disabled', false));
      expect(onChange).not.toHaveBeenCalled();
      await user.click(apply);
      expect(onChange).toHaveBeenCalledTimes(1);
      const result = onChange.mock.calls[0]![0];
      expect(result.root.nodes[0]!.permissions.plugins).toEqual([shell, codex]);
      expect(result.root.nodes[1]).toEqual(original.root.nodes[1]);
      expect(result.root.execution.permissions).toEqual(original.root.execution.permissions);
      expect(result.limits.permissions).toEqual(original.limits.permissions);
      const { dependencyGroups } = await import('./dependencyUpdates');
      expect(dependencyGroups(result, [command, siblingCommand], [])).toEqual([]);
    } else {
      await within(dialog).findByText('No incompatible contract updates are available.');
      expect(apply).toHaveProperty('disabled', true);
      expect(onChange).not.toHaveBeenCalled();
    }
    expect(draft).toEqual(original);
  },
);

it.each([
  { separateContracts: false, reverse: false },
  { separateContracts: true, reverse: false },
  { separateContracts: true, reverse: true },
])(
  'repairs shared enclosing plugin grants in one dependency update (separate contracts=$separateContracts, reversed=$reverse)',
  async ({ separateContracts, reverse }) => {
    const { draft, command } = commandFixture();
    const shell = { identity: 'shell', version: '0.10.0', digest: 'c'.repeat(64) };
    const previous = { identity: 'codex', version: '0.9.0', digest: '9'.repeat(64) };
    const current = { identity: 'codex', version: '0.10.0', digest: 'a'.repeat(64) };
    command.execution.plugin = shell;
    command.permissions!.plugins = [shell, current];
    const first = draft.root.nodes[0]!;
    first.build = { ...first.build!, ...command.execution };
    first.permissions.plugins = [shell, previous];
    const sibling = structuredClone(first);
    sibling.key = 'sibling';
    if (separateContracts)
      sibling.build!.execution_contract = {
        identity: 'sibling-checks',
        major: 1,
        digest: 'd'.repeat(64),
      };
    draft.root.nodes.push(sibling);
    draft.root.transitions[0]!.target = { kind: 'node', key: sibling.key };
    draft.root.transitions.push({
      predecessor: sibling.key,
      outcome: sibling.build!.result_outcome,
      target: { kind: 'terminal', key: 'finished' },
      max_repeats: 0,
      exhausted_terminal: null,
    });
    if (reverse) draft.root.nodes.reverse();
    for (const request of [draft.root.execution.permissions, draft.limits.permissions])
      request.plugins = [shell, previous];
    const commands = [command];
    if (separateContracts)
      commands.push({ ...command, execution: { ...command.execution, ...sibling.build } });
    const original = structuredClone(draft);
    const onChange = vi.fn<(next: S['FactoryFlowDefinitionDraft']) => void>();
    const api = {
      ...factoryApi,
      getAuthoringCapabilities: vi.fn(async () => ({ ...factoryIssueFieldsFixture(), commands })),
    };
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <FlowGraphEditor
          value={draft}
          choices={[]}
          subflows={[]}
          authoring={{ api, projectId: 'project' }}
          onChange={onChange}
        />
      </QueryClientProvider>,
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
    const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
    const apply = within(dialog).getByRole('button', { name: 'Apply to draft' });
    await waitFor(() => expect(apply).toHaveProperty('disabled', false));
    expect(onChange).not.toHaveBeenCalled();
    expect(draft).toEqual(original);
    await user.click(apply);
    expect(onChange).toHaveBeenCalledTimes(1);
    const result = onChange.mock.calls[0]![0];
    const before = [
      ...original.root.nodes.map((node) => node.permissions),
      original.root.execution.permissions,
      original.limits.permissions,
    ];
    const after = [
      ...result.root.nodes.map((node) => node.permissions),
      result.root.execution.permissions,
      result.limits.permissions,
    ];
    for (const [index, request] of after.entries())
      expect(request).toEqual({ ...before[index], plugins: [shell, current] });
    expect(result.root.nodes.map((node) => node.build)).toEqual(
      original.root.nodes.map((node) => node.build),
    );
    expect(result.root.execution.budget).toEqual(original.root.execution.budget);
    expect(result.limits.budget).toEqual(original.limits.budget);
    const { dependencyGroups } = await import('./dependencyUpdates');
    expect(dependencyGroups(result, commands, [])).toEqual([]);
    expect(draft).toEqual(original);
  },
);

it('keeps an auxiliary grant required by an unchanged profile candidate', async () => {
  const { dependencyGroups, prepareDependencies, dependencyUseKey } =
    await import('./dependencyUpdates');
  const { choice } = factoryRoleFixture();
  const flow = factoryProfileConfigurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const node = root.nodes[0]!;
  const candidate = node.profile_selection!.candidates.default!;
  const oldCodex = { identity: 'codex', version: '0.9.0', digest: '9'.repeat(64) };
  const codex = { ...oldCodex, version: '0.10.0', digest: 'a'.repeat(64) };
  const shell = { identity: 'shell', version: '0.10.0', digest: 'b'.repeat(64) };
  const current = { identity: 'analysis-runtime', major: 2, digest: 'c'.repeat(64) };
  candidate.build.plugin = shell;
  candidate.build.execution_contract = { ...current, major: 1, digest: 'd'.repeat(64) };
  candidate.profile.definition.toolchain.plugin = shell;
  candidate.profile.definition.permissions.plugins = [shell, oldCodex];
  const legacy = structuredClone(candidate);
  legacy.profile.reference = {
    ...legacy.profile.reference,
    id: '62000000-0000-4000-8000-000000000002',
  };
  legacy.build.execution_contract = null;
  node.profile_selection!.candidates.legacy = legacy;
  const replacement = structuredClone(candidate.profile);
  replacement.reference = { ...replacement.reference, version: 2, digest: 'e'.repeat(64) };
  replacement.definition.permissions.plugins = [shell, codex];
  for (const request of [node.permissions, root.execution.permissions, flow.limits.permissions])
    request.plugins = [shell, oldCodex];
  const draft = { root, limits: flow.limits, data_schemas: flow.data_schemas };
  const group = dependencyGroups(draft, [], [{ ...choice, execution_contract: current }])[0]!;
  const result = await prepareDependencies(
    draft,
    [{ group, target: group.targets[0]! }],
    {
      projectId: candidate.profile.reference.project_id,
      api: {
        ...factoryRolesApi,
        resolveExecutionBinding: vi.fn(async () => ({
          build: { ...candidate.build, execution_contract: current },
          incompatibility: null,
        })),
      },
    },
    new AbortController().signal,
    { [dependencyUseKey(group.uses[0]!)]: replacement },
  );
  expect(result.problems).toEqual([]);
  for (const request of [
    result.draft.root.nodes[0]!.permissions,
    result.draft.root.execution.permissions,
    result.draft.limits.permissions,
  ]) {
    expect(request.plugins).toContainEqual(oldCodex);
    expect(request.plugins).toContainEqual(codex);
  }
  expect(result.draft.root.nodes[0]!.profile_selection!.candidates.legacy).toEqual(legacy);
});

it('preserves the draft when installation changes after review', async () => {
  const { draft, command } = commandFixture();
  let advertised = command;
  const onChange = vi.fn();
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () => ({
      ...factoryIssueFieldsFixture(),
      commands: [advertised],
    })),
  };
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FlowGraphEditor
        value={draft}
        choices={[]}
        subflows={[]}
        authoring={{ api, projectId: 'project' }}
        onChange={onChange}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  await within(dialog).findByText('repository-checks · v1 → v2');
  advertised = { ...command, execution: { ...command.execution, task_digest: '9'.repeat(64) } };
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  expect((await within(dialog).findByRole('alert')).textContent).toContain('installation changed');
  expect(onChange).not.toHaveBeenCalled();
});

it('requires an explicit choice when a logical contract has several incompatible targets', async () => {
  const { draft, command } = commandFixture();
  const alternative: S['FactoryCommandAuthoringContract'] = {
    ...command,
    alias: 'Checks next',
    execution: {
      ...command.execution,
      execution_contract: { identity: 'repository-checks', major: 3, digest: 'a'.repeat(64) },
      result_output: 'new-checks.json',
    },
  };
  let observed = draft;
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () => ({
      ...factoryIssueFieldsFixture(),
      commands: [command, alternative],
    })),
  };
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FlowGraphEditor
        value={draft}
        choices={[]}
        subflows={[]}
        authoring={{ api, projectId: 'project' }}
        onChange={(next) => {
          observed = next;
        }}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  expect(within(dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
    'disabled',
    true,
  );
  await user.click(
    within(dialog).getByRole('combobox', { name: 'Replacement contract for repository-checks' }),
  );
  await user.click(screen.getByRole('option', { name: /Checks next · v3/ }));
  expect(within(dialog).getByText('new-checks.json')).toBeTruthy();
  expect(within(dialog).getByText('Required access and resources')).toBeTruthy();
  expect(observed).toBe(draft);
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  expect(observed.root.nodes[0]!.build!.execution_contract!.major).toBe(3);
  expect(observed.root.nodes[0]!.build!.result_output).toBe('new-checks.json');
});

it('updates every profile candidate through discovery and resolution while preserving profile settings and policy', async () => {
  const { profile, choice } = factoryRoleFixture();
  const flow = factoryProfileConfigurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const node = root.nodes[0]!;
  const before = { identity: 'analysis-runtime', major: 1, digest: 'a'.repeat(64) };
  const after = { ...before, major: 2, digest: 'b'.repeat(64) };
  const existing = node.profile_selection!.candidates.default!;
  existing.build.execution_contract = before;
  existing.build.capture_write_paths = ['tools'];
  node.profile_selection!.candidates.second = {
    profile: { ...profile, reference: { ...profile.reference, version: 2 } },
    build: { ...existing.build },
  };
  node.profile_selection!.policy = { mode: 'manual', candidate: 'second' };
  const draft: S['FactoryFlowDefinitionDraft'] = {
    root,
    limits: flow.limits,
    data_schemas: flow.data_schemas,
  };
  const original = structuredClone(draft);
  let observed = draft;
  const roles = {
    ...factoryRolesApi,
    listRoles: vi.fn(async () => ({ items: [], next_cursor: null, total: 0 })),
    listCapabilities: vi.fn(async (_project: string, cursor: string | null) => ({
      items: cursor ? [{ ...choice, execution_contract: after }] : [],
      next_cursor: cursor ? null : 'next',
      total: 1,
    })),
    resolveExecutionBinding: vi.fn(
      async (_project: string, request: S['ResolveFactoryExecutionBindingRequest']) => ({
        build: {
          ...existing.build,
          execution_contract: after,
          task_digest: String(request.profile.version).repeat(64),
        },
        incompatibility: null,
      }),
    ),
  };
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () => factoryIssueFieldsFixture()),
  };
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FlowGraphEditor
        value={draft}
        choices={[]}
        subflows={[]}
        roles={{ api: roles, projectId: 'project' }}
        authoring={{ api, projectId: 'project' }}
        onChange={(next) => {
          observed = next;
        }}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  expect(await within(dialog).findByText('analysis-runtime · v1 → v2')).toBeTruthy();
  expect(within(dialog).getAllByText('AI profile settings are unchanged.').length).toBe(2);
  expect(observed).toBe(draft);
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  expect(
    observed.root.nodes[0]!.profile_selection!.candidates.default!.build.execution_contract,
  ).toEqual(after);
  expect(
    observed.root.nodes[0]!.profile_selection!.candidates.second!.build.execution_contract,
  ).toEqual(after);
  expect(observed.root.nodes[0]!.profile_selection!.policy).toEqual(
    original.root.nodes[0]!.profile_selection!.policy,
  );
  expect(observed.root.nodes[0]!.profile_selection!.candidates.second!.profile).toEqual(
    original.root.nodes[0]!.profile_selection!.candidates.second!.profile,
  );
  expect(
    observed.root.nodes[0]!.profile_selection!.candidates.default!.build.capture_write_paths,
  ).toEqual(['tools']);
  expect(observed.root.transitions).toEqual(original.root.transitions);
  expect(roles.listCapabilities.mock.calls.some((call) => call[1] === 'next')).toBe(true);
});

it.each([0, 1000])(
  'distinguishes replacement profiles with %i ms of selection overhead',
  async (overhead) => {
    const { profile, choice } = factoryRoleFixture();
    const flow = factoryProfileConfigurationFixture().configuration.flow;
    const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
    void _reference;
    const binding = root.nodes[0]!.profile_selection!.candidates.default!.build;
    root.nodes[0]!.profile_selection!.selection_budget.elapsed_millis = overhead;
    root.nodes[0]!.budget.max_elapsed_millis =
      profile.definition.budget.max_elapsed_millis + overhead;
    binding.execution_contract = { identity: 'analysis-runtime', major: 1, digest: 'a'.repeat(64) };
    const current = { identity: 'analysis-runtime', major: 2, digest: 'b'.repeat(64) };
    const replacement = {
      ...profile,
      reference: { ...profile.reference, version: 2 },
      definition: {
        ...profile.definition,
        name: 'Next settings',
        instructions: ['Review the new protocol.'],
        permissions: { ...profile.definition.permissions, network_hosts: ['new-api.example'] },
      },
    };
    const incompatible = {
      ...replacement,
      reference: {
        ...replacement.reference,
        id: '62000000-0000-4000-8000-000000000002',
        digest: 'd'.repeat(64),
      },
    };
    const draft: S['FactoryFlowDefinitionDraft'] = {
      root,
      limits: flow.limits,
      data_schemas: flow.data_schemas,
    };
    let observed = draft;
    const roles = {
      ...factoryRolesApi,
      listRoles: vi.fn(async () => ({ items: [], total: 0, next_cursor: null })),
      listProfiles: vi.fn(async () => ({
        items: [incompatible, replacement].map((item) => ({
          reference: item.reference,
          role: item.role,
          name: item.definition.name,
          toolchain: item.definition.toolchain,
          template: null,
        })),
        total: 2,
        next_cursor: null,
      })),
      listCapabilities: vi.fn(async () => ({
        items: [{ ...choice, execution_contract: current }],
        total: 1,
        next_cursor: null,
      })),
      getProfile: vi.fn(async () => replacement),
      resolveExecutionBinding: vi.fn(
        async (
          _project: string,
          request: S['ResolveFactoryExecutionBindingRequest'],
        ): Promise<S['FactoryExecutionBindingResolution']> =>
          request.profile.version === 1 || request.profile.id === incompatible.reference.id
            ? { build: null, incompatibility: 'profile_incompatible' }
            : {
                build: { ...binding, execution_contract: current, task_digest: 'c'.repeat(64) },
                incompatibility: null,
              },
      ),
    };
    const api = {
      ...factoryApi,
      getAuthoringCapabilities: vi.fn(async () => factoryIssueFieldsFixture()),
    };
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <FlowGraphEditor
          value={draft}
          choices={[]}
          subflows={[]}
          roles={{ api: roles, projectId: 'project' }}
          authoring={{ api, projectId: 'project' }}
          onChange={(next) => {
            observed = next;
          }}
        />
      </QueryClientProvider>,
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
    const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
    await within(dialog).findByRole('alert');
    expect(within(dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
      'disabled',
      true,
    );
    const options = await within(dialog).findAllByRole('button', { name: 'Next settings · v2' });
    expect(options).toHaveLength(2);
    expect(await within(dialog).findByText('Compatible with the selected contract')).toBeTruthy();
    expect(within(options[0]!.closest('li')!).getByText('Incompatible')).toBeTruthy();
    expect(options[0]).toHaveProperty('disabled', true);
    expect(options[1]).toHaveProperty('disabled', false);
    expect(
      within(options[0]!.closest('li')!).getByText('ID: 62000000-0000-4000-8000-000000000002'),
    ).toBeTruthy();
    expect(observed).toBe(draft);
    await user.click(options[1]!);
    expect(await within(dialog).findByText(/Review the new protocol\./)).toBeTruthy();
    expect(observed).toBe(draft);
    await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
    expect(observed.root.nodes[0]!.profile_selection!.candidates.default!.profile).toEqual(
      replacement,
    );
    expect(observed.root.nodes[0]!.permissions.network_hosts).toContain('new-api.example');
  },
);

it.each(['default', 'outcomes', 'mixed', 'stale', 'partial', 'narrowed'] as const)(
  'reviews a schema revision with %s mappings and retains independent inputs and capture settings',
  async (outputs) => {
    const { draft, command, old } = commandFixture();
    const currentExecutor = outputs === 'stale' || outputs === 'partial' || outputs === 'narrowed';
    const prior = draft.data_schemas[0]!.reference;
    const report: S['FactoryFlowDataSchema'] = {
      reference: { ...prior, digest: 'f'.repeat(64) },
      shape: {
        type: 'object',
        fields: {
          verdict: { required: true, value: { type: 'enum', values: ['passed', 'failed'] } },
        },
      },
    };
    command.execution.execution_contract = currentExecutor
      ? old
      : { ...old, digest: 'b'.repeat(64) };
    command.output_definition = report;
    if (currentExecutor) {
      draft.root.nodes[0]!.outcomes[0]!.schema = report.reference;
      draft.data_schemas.push(report);
    }
    const verifier = { identity: 'independent-verifier', version: 'v2', digest: 'e'.repeat(64) };
    command.evidence = [
      {
        kind: 'verification',
        output_kind: 'report',
        schema: report.reference,
        tool: verifier,
        plugin: verifier,
      },
    ];
    draft.root.nodes[0]!.build!.capture_write_paths = ['tools'];
    const consumer = {
      ...structuredClone(draft.root.nodes[0]!),
      key: 'consumer',
      kind: 'join' as const,
      build: null,
      input_schema: prior,
    };
    draft.root.nodes.push(consumer);
    const routingGate: S['FactoryFlowNodeDefinition'] = {
      ...structuredClone(consumer),
      key: 'route-report',
      kind: 'deterministic_gate',
      outcomes: [{ ...consumer.outcomes[0]!, schema: prior }],
      input_binding: {
        sources: { report: { source: 'predecessor', view: 'payload', path: '' } },
        mapping: { value: { mapping: 'pointer', path: '/report' } },
      },
      gate: {
        policy: command.execution.plugin,
        parameters: {
          rules:
            outputs === 'mixed'
              ? [
                  {
                    outcome: 'independent',
                    when: { operation: 'exists', operand: { source: 'literal', value: true } },
                  },
                ]
              : [],
          fallback: 'checked',
          ...(outputs === 'outcomes'
            ? { outputs: { checked: { value: { mapping: 'pointer', path: '' } } } }
            : {
                default_output: { value: { mapping: 'pointer', path: '' } },
                ...(outputs === 'mixed'
                  ? { outputs: { independent: { value: { mapping: 'constant', value: {} } } } }
                  : {}),
              }),
        },
      },
    };
    if (outputs === 'mixed')
      routingGate.outcomes.push({ ...routingGate.outcomes[0]!, key: 'independent', schema: prior });
    draft.root.nodes.push(routingGate);
    draft.root.transitions[0]!.target = { kind: 'node', key: routingGate.key };
    draft.root.transitions.push({
      ...draft.root.transitions[0]!,
      predecessor: routingGate.key,
      target: { kind: 'terminal', key: 'finished' },
    });
    draft.root.terminals.push({ key: 'independent', schema: prior });
    draft.root.data_projections = [
      { predecessor: 'verify', outcome: 'checked', successor: 'consumer', schema: prior },
    ];
    if (outputs === 'partial') {
      // An earlier update saved the new input but left copied outputs old.
      routingGate.input_schema = report.reference;
      const last = { ...structuredClone(routingGate), key: 'route-last', input_schema: prior };
      // Reverse storage order proves that an output-only repair propagates to the next gate.
      draft.root.nodes.splice(2, 0, last);
      draft.root.transitions[1]!.target = { kind: 'node', key: last.key };
      draft.root.transitions.push({
        ...draft.root.transitions[1]!,
        predecessor: last.key,
        target: { kind: 'terminal', key: 'finished' },
      });
      draft.root.data_projections[0]!.schema = report.reference;
    }
    if (outputs === 'narrowed') {
      // A valid editor state before validation: the node still requests access
      // that the operator has deliberately removed from both enclosing requests.
      draft.root.nodes[0]!.permissions.network_hosts = ['operator-request.example'];
      draft.root.execution.permissions.network_hosts = [];
      draft.limits.permissions.network_hosts = [];
    }
    const original = structuredClone(draft);
    let observed = draft;
    const api = {
      ...factoryApi,
      getAuthoringCapabilities: vi.fn(async () => ({
        ...factoryIssueFieldsFixture(),
        commands: [command],
      })),
    };
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <FlowGraphEditor
          value={draft}
          choices={[]}
          subflows={[]}
          authoring={{ api, projectId: 'project' }}
          onChange={(next) => {
            observed = next;
          }}
        />
      </QueryClientProvider>,
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
    let dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
    if (!currentExecutor) {
      await within(dialog).findByText('repository-checks · v1 → v1');
      await user.click(within(dialog).getByText('Input, result and evidence contracts'));
      expect(within(dialog).getAllByText(/ffffffff/).length).toBeGreaterThan(0);
    }
    const connected = await within(dialog).findByRole('region', {
      name: 'Connected schema changes',
    });
    expect(connected.textContent).toContain('route-report');
    expect(connected.textContent).toContain('finished');
    if (outputs === 'partial') expect(connected.textContent).not.toContain('consumer');
    else expect(connected.textContent).toContain('consumer');
    expect(connected.textContent).not.toContain('independent');
    expect(
      within(connected)
        .getAllByRole('columnheader')
        .map((item) => item.textContent),
    ).toContain('Before');
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
        'disabled',
        false,
      ),
    );
    expect(observed).toBe(draft);
    expect(draft).toEqual(original);
    if (currentExecutor) {
      await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
      expect(screen.queryByRole('dialog')).toBeNull();
      expect(draft).toEqual(original);
      await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
      dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
      await within(dialog).findByRole('region', { name: 'Connected schema changes' });
    }
    await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
    if (currentExecutor) {
      expect(observed.root.execution.permissions).toEqual(original.root.execution.permissions);
      expect(observed.limits.permissions).toEqual(original.limits.permissions);
      expect(observed.root.nodes.map((node) => node.permissions)).toEqual(
        original.root.nodes.map((node) => node.permissions),
      );
    }
    expect(observed.root.nodes[0]!.outcomes[0]!.schema).toEqual(report.reference);
    if (!currentExecutor) expect(observed.root.nodes[0]!.build!.evidence).toEqual(command.evidence);
    expect(observed.root.nodes[0]!.build!.capture_write_paths).toEqual(['tools']);
    expect(observed.root.data_projections[0]!.schema).toEqual(report.reference);
    expect(observed.root.terminals).toEqual([
      { key: 'finished', schema: report.reference },
      { key: 'independent', schema: prior },
    ]);
    expect(observed.root.nodes[1]).toEqual(consumer);
    const repaired = observed.root.nodes.find((node) => node.key === routingGate.key)!;
    expect(repaired.input_schema).toEqual(report.reference);
    expect(repaired.outcomes[0]!.schema).toEqual(report.reference);
    expect(repaired.input_binding).toEqual(routingGate.input_binding);
    expect(repaired.gate).toEqual(routingGate.gate);
    if (outputs === 'mixed') expect(repaired.outcomes[1]!.schema).toEqual(prior);
    if (outputs === 'partial') {
      const last = observed.root.nodes.find((node) => node.key === 'route-last')!;
      expect(last.input_schema).toEqual(report.reference);
      expect(last.outcomes[0]!.schema).toEqual(report.reference);
      expect(observed.root.nodes[0]!.build).toEqual(original.root.nodes[0]!.build);
    }
    expect(observed.data_schemas).toContainEqual(report);
  },
);

it.each([false, true])(
  'replaces obsolete executor grants and retains independently used grants (shared=%s)',
  async (shared) => {
    const { draft, command } = commandFixture();
    const oldTool = draft.root.nodes[0]!.build!.tool;
    const plugin = { ...command.execution.plugin, version: 'v2', digest: 'a'.repeat(64) };
    const tool = { ...oldTool, version: 'v2', digest: 'b'.repeat(64) };
    const independent = { identity: 'separate-tool', version: 'v1', digest: 'c'.repeat(64) };
    command.execution = { ...command.execution, tool, plugin };
    command.permissions = {
      ...command.permissions!,
      plugins: [plugin],
      executables: [tool],
      commands: [{ executable: tool, arguments: [{ kind: 'exact', value: '--safe' }] }],
    };
    const permissions = {
      ...draft.root.nodes[0]!.permissions,
      plugins: [oldTool, independent],
      executables: [oldTool, independent],
      commands: [{ executable: oldTool, arguments: [{ kind: 'exact' as const, value: '--safe' }] }],
    };
    draft.root.nodes[0]!.permissions = structuredClone(permissions);
    draft.root.execution.permissions = structuredClone(permissions);
    draft.limits.permissions = structuredClone(permissions);
    if (shared)
      draft.root.nodes.push({
        ...structuredClone(draft.root.nodes[0]!),
        key: 'independent-ci',
        build: { ...draft.root.nodes[0]!.build!, execution_contract: null },
      });
    let observed = draft;
    const api = {
      ...factoryApi,
      getAuthoringCapabilities: vi.fn(async () => ({
        ...factoryIssueFieldsFixture(),
        commands: [command],
      })),
    };
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <FlowGraphEditor
          value={draft}
          choices={[]}
          subflows={[]}
          authoring={{ api, projectId: 'project' }}
          onChange={(next) => {
            observed = next;
          }}
        />
      </QueryClientProvider>,
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
    const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
    await within(dialog).findByText('repository-checks · v1 → v2');
    await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
    expect(observed.root.nodes[0]!.permissions.plugins).toEqual([independent, plugin]);
    expect(observed.root.nodes[0]!.permissions.executables).toEqual([independent, tool]);
    expect(observed.root.nodes[0]!.permissions.commands).toEqual(command.permissions.commands);
    expect(
      observed.root.execution.permissions.plugins.some((ref) => ref.digest === oldTool.digest),
    ).toBe(shared);
    expect(observed.limits.permissions.plugins.some((ref) => ref.digest === oldTool.digest)).toBe(
      shared,
    );
    if (shared) expect(observed.root.nodes[1]!.permissions).toEqual(permissions);
  },
);

it('projects only the selected profile executable grant and argv when adopting a qualified revision', async () => {
  const { profile, choice } = factoryRoleFixture();
  const flow = factoryProfileConfigurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const candidate = root.nodes[0]!.profile_selection!.candidates.default!;
  const oldTool = profile.definition.toolchain.executable;
  const newTool = { ...oldTool, digest: 'd'.repeat(64) };
  const independent = { identity: 'separate-reader', version: 'v1', digest: 'e'.repeat(64) };
  const permissions: S['FactoryPermissions'] = {
    ...profile.definition.permissions,
    executables: [oldTool, independent],
    commands: [{ executable: oldTool, arguments: [{ kind: 'exact', value: '--structured' }] }],
  };
  candidate.profile.definition.permissions = permissions;
  root.nodes[0]!.permissions = structuredClone(permissions);
  candidate.build.execution_contract = {
    identity: 'analysis-runtime',
    major: 1,
    digest: 'a'.repeat(64),
  };
  const current = { identity: 'analysis-runtime', major: 2, digest: 'b'.repeat(64) };
  const original = structuredClone(candidate.profile);
  const draft: S['FactoryFlowDefinitionDraft'] = {
    root,
    limits: flow.limits,
    data_schemas: flow.data_schemas,
  };
  let observed = draft;
  const roles = {
    ...factoryRolesApi,
    listRoles: vi.fn(async () => ({ items: [], total: 0, next_cursor: null })),
    listCapabilities: vi.fn(async () => ({
      items: [
        {
          ...choice,
          execution_contract: current,
          toolchain: { ...choice.toolchain, executable: newTool },
        },
      ],
      total: 1,
      next_cursor: null,
    })),
    resolveExecutionBinding: vi.fn(async () => ({
      build: { ...candidate.build, tool: newTool, execution_contract: current },
      incompatibility: null,
    })),
  };
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () => factoryIssueFieldsFixture()),
  };
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FlowGraphEditor
        value={draft}
        choices={[]}
        subflows={[]}
        roles={{ api: roles, projectId: 'project' }}
        authoring={{ api, projectId: 'project' }}
        onChange={(next) => {
          observed = next;
        }}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  await within(dialog).findByText('analysis-runtime · v1 → v2');
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  expect(observed.root.nodes[0]!.permissions.executables).toEqual([independent, newTool]);
  expect(observed.root.nodes[0]!.permissions.commands).toEqual([
    { executable: newTool, arguments: [{ kind: 'exact', value: '--structured' }] },
  ]);
  expect(observed.root.nodes[0]!.profile_selection!.candidates.default!.profile).toEqual(original);
});

it('keeps dependency updates unavailable while process criteria have an independent unsaved form', async () => {
  const { draft, command } = commandFixture();
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () => ({
      ...factoryIssueFieldsFixture(),
      commands: [command],
    })),
  };
  const documents = {
    api: { ...projectDocumentsApi, list: vi.fn(async () => ({ items: [], next_cursor: null })) },
    projectId: 'project',
  };
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FlowGraphEditor
        value={draft}
        choices={[]}
        subflows={[]}
        documents={documents}
        authoring={{ api, projectId: 'project' }}
        onChange={vi.fn()}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Edit completion criteria' }));
  await user.type(
    screen.getByRole('textbox', { name: 'Completion criteria' }),
    'Keep my unsaved criteria.',
  );
  expect(screen.getByRole('button', { name: 'Update pipeline dependencies' })).toHaveProperty(
    'disabled',
    true,
  );
  expect(screen.getByRole('textbox', { name: 'Completion criteria' })).toHaveProperty(
    'value',
    'Keep my unsaved criteria.',
  );
});

it('retains the draft and offers a fresh review when discovery is unavailable', async () => {
  const { draft, command } = commandFixture();
  let unavailable = true;
  const onChange = vi.fn();
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () => {
      if (unavailable) throw new Error('offline');
      return { ...factoryIssueFieldsFixture(), commands: [command] };
    }),
  };
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FlowGraphEditor
        value={draft}
        choices={[]}
        subflows={[]}
        authoring={{ api, projectId: 'project' }}
        onChange={onChange}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  await within(dialog).findByRole('alert');
  expect(within(dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
    'disabled',
    true,
  );
  unavailable = false;
  await user.click(within(dialog).getByRole('button', { name: 'Retry' }));
  await within(dialog).findByText('repository-checks · v1 → v2');
  expect(within(dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
    'disabled',
    false,
  );
  expect(onChange).not.toHaveBeenCalled();
});

it.each(['compatible', 'unavailable'] as const)(
  'does not rewrite a draft for a %s installation',
  async (state) => {
    const { draft, command, old } = commandFixture();
    command.execution.execution_contract =
      state === 'compatible' ? old : { ...old, identity: 'unrelated-contract' };
    command.execution.tool = { ...command.execution.tool, digest: 'f'.repeat(64) };
    const onChange = vi.fn();
    const api = {
      ...factoryApi,
      getAuthoringCapabilities: vi.fn(async () => ({
        ...factoryIssueFieldsFixture(),
        commands: [command],
      })),
    };
    render(
      <QueryClientProvider client={createConsoleQueryClient()}>
        <FlowGraphEditor
          value={draft}
          choices={[]}
          subflows={[]}
          authoring={{ api, projectId: 'project' }}
          onChange={onChange}
        />
      </QueryClientProvider>,
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
    const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
    await within(dialog).findByText(
      state === 'compatible'
        ? 'No incompatible contract updates are available.'
        : 'No available implementation of this logical contract. Check the installation or choose an executor in the step editor.',
    );
    expect(within(dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
      'disabled',
      true,
    );
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.activeElement).toBe(
      screen.getByRole('button', { name: 'Update pipeline dependencies' }),
    );
    expect(onChange).not.toHaveBeenCalled();
  },
);

it('cancels an in-flight discovery without reopening the dialog or editing the draft', async () => {
  const { draft, command } = commandFixture();
  let finish!: (value: S['FactoryAuthoringCapabilities']) => void;
  const delayed = new Promise<S['FactoryAuthoringCapabilities']>((resolve) => {
    finish = resolve;
  });
  const api = { ...factoryApi, getAuthoringCapabilities: vi.fn(async () => delayed) };
  const onChange = vi.fn();
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FlowGraphEditor
        value={draft}
        choices={[]}
        subflows={[]}
        authoring={{ api, projectId: 'project' }}
        onChange={onChange}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  expect(within(dialog).getByRole('status')).toBeTruthy();
  await user.keyboard('{Escape}');
  await act(async () => {
    finish({ ...factoryIssueFieldsFixture(), commands: [command] });
  });
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(document.activeElement).toBe(
    screen.getByRole('button', { name: 'Update pipeline dependencies' }),
  );
  expect(onChange).not.toHaveBeenCalled();
});

it('keeps a concurrently edited draft when installation revalidation returns late', async () => {
  const { draft, command } = commandFixture();
  const capabilities = { ...factoryIssueFieldsFixture(), commands: [command] };
  let finish!: (value: S['FactoryAuthoringCapabilities']) => void;
  let delay = false;
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () =>
      delay
        ? new Promise<S['FactoryAuthoringCapabilities']>((resolve) => {
            finish = resolve;
          })
        : capabilities,
    ),
  };
  const onChange = vi.fn();
  const client = createConsoleQueryClient();
  const editor = (value: S['FactoryFlowDefinitionDraft']) => (
    <QueryClientProvider client={client}>
      <FlowGraphEditor
        value={value}
        choices={[]}
        subflows={[]}
        authoring={{ api, projectId: 'project' }}
        onChange={onChange}
      />
    </QueryClientProvider>
  );
  const view = render(editor(draft));
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  await within(dialog).findByText('repository-checks · v1 → v2');
  delay = true;
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  view.rerender(editor({ ...draft, root: { ...draft.root, name: 'Changed while reviewing' } }));
  await act(async () => {
    finish(capabilities);
  });
  expect(within(dialog).getByRole('alert')).toBeTruthy();
  expect(screen.getByRole('textbox', { name: 'Pipeline name' })).toHaveProperty(
    'value',
    'Changed while reviewing',
  );
  expect(onChange).not.toHaveBeenCalled();
});

it('uses a declared output schema reference even when discovery does not repeat its definition', async () => {
  const { draft, command } = commandFixture();
  const report: S['FactoryFlowDataSchema'] = {
    reference: { identity: 'declared.report', version: 'v2', digest: 'e'.repeat(64) },
    shape: { type: 'boolean' },
  };
  draft.data_schemas.push(report);
  delete command.output_definition;
  command.output_schema = report.reference;
  let observed = draft;
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () => ({
      ...factoryIssueFieldsFixture(),
      commands: [command],
    })),
  };
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FlowGraphEditor
        value={draft}
        choices={[]}
        subflows={[]}
        authoring={{ api, projectId: 'project' }}
        onChange={(next) => {
          observed = next;
        }}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  await within(dialog).findByText('repository-checks · v1 → v2');
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  expect(observed.root.nodes[0]!.outcomes[0]!.schema).toEqual(report.reference);
});

it('keeps deliberate manual Run budgets when an adoption does not change node resource needs', async () => {
  const { draft, command } = commandFixture();
  const budget = {
    max_attempts: 10,
    max_elapsed_millis: 1000,
    max_tokens: 100,
    max_cost_micro_units: 100,
    max_output_bytes: 1000,
  };
  draft.root.nodes[0]!.budget = structuredClone(budget);
  draft.root.nodes[0]!.permissions.resources.elapsed_millis = 10;
  draft.root.nodes[0]!.permissions.outputs.max_artifact_bytes = 10;
  draft.root.nodes[0]!.permissions.outputs.max_report_bytes = 10;
  command.permissions = structuredClone(draft.root.nodes[0]!.permissions);
  draft.root.nodes.push({
    ...structuredClone(draft.root.nodes[0]!),
    key: 'separate',
    kind: 'join',
    build: null,
  });
  draft.root.execution.budget = structuredClone(budget);
  draft.limits.budget = structuredClone(budget);
  let observed = draft;
  const api = {
    ...factoryApi,
    getAuthoringCapabilities: vi.fn(async () => ({
      ...factoryIssueFieldsFixture(),
      commands: [command],
    })),
  };
  render(
    <QueryClientProvider client={createConsoleQueryClient()}>
      <FlowGraphEditor
        value={draft}
        choices={[]}
        subflows={[]}
        authoring={{ api, projectId: 'project' }}
        onChange={(next) => {
          observed = next;
        }}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  await within(dialog).findByText('repository-checks · v1 → v2');
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  expect(observed.root.nodes.map((node) => node.budget)).toEqual([budget, budget]);
  expect(observed.root.execution.budget).toEqual(budget);
  expect(observed.limits.budget).toEqual(budget);
});

it('keeps fifteen minutes for test authoring when replacing a compatible five-minute verification profile', async () => {
  const { dependencyGroups, prepareDependencies } = await import('./dependencyUpdates');
  const { choice } = factoryRoleFixture();
  const flow = factoryProfileConfigurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const node = root.nodes[0]!;
  node.key = 'protected_tests';
  node.budget.max_elapsed_millis = 900000;
  const candidate = node.profile_selection!.candidates.default!;
  candidate.profile.definition.budget.max_elapsed_millis = 300000;
  candidate.build.execution_contract = {
    identity: 'test-author',
    major: 1,
    digest: 'a'.repeat(64),
  };
  const current = { identity: 'test-author', major: 2, digest: 'b'.repeat(64) };
  const draft = { root, limits: flow.limits, data_schemas: flow.data_schemas };
  const group = dependencyGroups(draft, [], [{ ...choice, execution_contract: current }])[0]!;
  const api = {
    ...factoryRolesApi,
    listProfiles: vi.fn(async () => ({ items: [], next_cursor: null, total: 0 })),
    resolveExecutionBinding: vi.fn(async () => ({
      build: { ...candidate.build, execution_contract: current },
      incompatibility: null,
    })),
  };
  const roles = { api, projectId: candidate.profile.reference.project_id };
  const updates = [{ group, target: group.targets[0]! }];
  const denied = await prepareDependencies(draft, updates, roles, new AbortController().signal);
  expect(denied.problems.map((use) => use.node)).toEqual(['protected_tests']);
  expect(candidate.profile.definition.budget.max_elapsed_millis).toBe(300000);
  const author = structuredClone(candidate.profile);
  author.definition.budget.max_elapsed_millis = 900000;
  const accepted = await prepareDependencies(draft, updates, roles, new AbortController().signal, {
    [JSON.stringify(['protected_tests', 'default'])]: author,
  });
  expect(accepted.problems).toEqual([]);
  expect(
    accepted.draft.root.nodes[0]!.profile_selection!.candidates.default!.profile.definition.budget
      .max_elapsed_millis,
  ).toBe(900000);
  expect(accepted.draft.root.nodes[0]!.budget.max_elapsed_millis).toBe(900000);
});

it('offers profile repair when the installed contract is current but the saved profile shortens the step', async () => {
  const { dependencyGroups } = await import('./dependencyUpdates');
  const { choice } = factoryRoleFixture();
  const flow = factoryProfileConfigurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const node = root.nodes[0]!;
  node.budget.max_elapsed_millis = 900000;
  const candidate = node.profile_selection!.candidates.default!;
  candidate.profile.definition.budget.max_elapsed_millis = 300000;
  candidate.build.execution_contract = {
    identity: 'test-author',
    major: 1,
    digest: 'a'.repeat(64),
  };
  const groups = dependencyGroups(
    { root, limits: flow.limits, data_schemas: flow.data_schemas },
    [],
    [{ ...choice, execution_contract: candidate.build.execution_contract }],
  );
  expect(groups).toHaveLength(1);
  expect(groups[0]!.targets).toHaveLength(1);
});

it('repairs the time limit in one dependency update using an otherwise identical published profile', async () => {
  const { dependencyGroups, prepareDependencies } = await import('./dependencyUpdates');
  const { choice } = factoryRoleFixture();
  const flow = factoryProfileConfigurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const node = root.nodes[0]!;
  node.budget.max_elapsed_millis = 900000;
  const candidate = node.profile_selection!.candidates.default!;
  candidate.profile.definition.budget.max_elapsed_millis = 300000;
  candidate.build.execution_contract = {
    identity: 'test-author',
    major: 1,
    digest: 'a'.repeat(64),
  };
  const author = structuredClone(candidate.profile);
  author.reference = { ...author.reference, version: 2, digest: 'c'.repeat(64) };
  author.definition.name = 'Test author';
  author.definition.budget.max_elapsed_millis = 900000;
  const draft = { root, limits: flow.limits, data_schemas: flow.data_schemas };
  const group = dependencyGroups(
    draft,
    [],
    [{ ...choice, execution_contract: candidate.build.execution_contract }],
  )[0]!;
  const api = {
    ...factoryRolesApi,
    listProfiles: vi.fn(async () => ({
      items: [
        {
          reference: author.reference,
          role: author.role,
          name: author.definition.name,
          toolchain: author.definition.toolchain,
          template: null,
        },
      ],
      next_cursor: null,
      total: 1,
    })),
    getProfile: vi.fn(async () => author),
    resolveExecutionBinding: vi.fn(async () => ({ build: candidate.build, incompatibility: null })),
  };
  const repaired = await prepareDependencies(
    draft,
    [{ group, target: group.targets[0]! }],
    { api, projectId: author.reference.project_id },
    new AbortController().signal,
  );
  expect(repaired.problems).toEqual([]);
  expect(repaired.draft.root.nodes[0]!.profile_selection!.candidates.default!.profile).toEqual(
    author,
  );
  expect(candidate.profile.definition.budget.max_elapsed_millis).toBe(300000);
  expect(repaired.draft.root.nodes[0]!.budget.max_elapsed_millis).toBe(900000);
  expect(repaired.draft.root.nodes[0]!.permissions).toEqual(node.permissions);
  expect(repaired.draft.root.execution.permissions).toEqual(draft.root.execution.permissions);
  expect(repaired.draft.limits.permissions).toEqual(draft.limits.permissions);
  author.definition.credential_purpose = 'evaluator';
  const otherPurpose = await prepareDependencies(
    draft,
    [{ group, target: group.targets[0]! }],
    { api, projectId: author.reference.project_id },
    new AbortController().signal,
  );
  expect(otherPurpose.problems).toHaveLength(1);
  author.definition.credential_purpose = candidate.profile.definition.credential_purpose;
  author.definition.instructions = [
    'Different agent instructions must require explicit selection.',
  ];
  const different = await prepareDependencies(
    draft,
    [{ group, target: group.targets[0]! }],
    { api, projectId: author.reference.project_id },
    new AbortController().signal,
  );
  expect(different.problems).toHaveLength(1);
});

it('requires explicit selection when the published stand Tester pair has different token budgets', async () => {
  const { execFileSync } = await import('node:child_process');
  const { fileURLToPath } = await import('node:url');
  const { resolve, dirname } = await import('node:path');
  const { dependencyGroups, dependencyUseKey, prepareDependencies } =
    await import('./dependencyUpdates');
  // Generate the real installer profiles with schema fixtures so the test runs without a Server image.
  const [verification, preparation]: S['FactoryRoleProfileDefinition'][] = JSON.parse(
    execFileSync(
      process.platform === 'win32' ? 'python' : 'python3',
      [
        '-c',
        `
import json,sys
sys.path.insert(0, 'tools')
sys.path.insert(0, 'tools/tests')
import factory_delivery_setup as setup
from test_factory_delivery_setup import fixture_delivery_schemas, model_installation_fixture
catalog, project, capture, build, _ = model_installation_fixture()
installed = setup.delivery_models(
    catalog, project, capture, ['tools'],
    code_build={**build, 'id': '4b525743-53a3-4f58-a85a-6fd8381f4aec'},
    flow_schemas=fixture_delivery_schemas(),
)
profiles = installed['projects'][0]['role_profiles']
print(json.dumps([profiles[mode]['ceiling'] for mode in (setup.TESTER_ANALYZE_MODE, setup.TESTER_PREPARE_MODE)]))
`,
      ],
      { cwd: resolve(dirname(fileURLToPath(import.meta.url)), '../../../..'), encoding: 'utf8' },
    ),
  );
  expect(verification!.credential_purpose).toBe('model');
  expect(preparation!.credential_purpose).toBe('evaluator');
  expect(preparation!.budget.max_tokens).toBeGreaterThan(verification!.budget.max_tokens);
  const { choice } = factoryRoleFixture();
  const flow = factoryProfileConfigurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const node = root.nodes[0]!;
  const selectionTime = 1000;
  const stepTime = preparation!.budget.max_elapsed_millis + selectionTime;
  node.budget.max_elapsed_millis = stepTime;
  node.profile_selection!.selection_budget.elapsed_millis = selectionTime;
  const candidate = node.profile_selection!.candidates.default!;
  candidate.profile.definition = verification!;
  candidate.build.execution_contract = {
    identity: 'test-author',
    major: 1,
    digest: 'a'.repeat(64),
  };
  const author = {
    ...candidate.profile,
    reference: { ...candidate.profile.reference, version: 2, digest: 'c'.repeat(64) },
    definition: preparation!,
  };
  const draft = { root, limits: flow.limits, data_schemas: flow.data_schemas };
  const group = dependencyGroups(
    draft,
    [],
    [{ ...choice, execution_contract: candidate.build.execution_contract }],
  )[0]!;
  const api = {
    ...factoryRolesApi,
    listProfiles: vi.fn(async () => ({
      items: [
        {
          reference: author.reference,
          role: author.role,
          name: author.definition.name,
          toolchain: author.definition.toolchain,
          template: null,
        },
      ],
      next_cursor: null,
      total: 1,
    })),
    getProfile: vi.fn(async () => author),
    resolveExecutionBinding: vi.fn(async () => ({ build: candidate.build, incompatibility: null })),
  };
  const updates = [{ group, target: group.targets[0]! }];
  const services = { api, projectId: author.reference.project_id };
  const signal = new AbortController().signal;
  const preview = await prepareDependencies(draft, updates, services, signal);
  expect(preview.problems).toHaveLength(1);
  expect(api.resolveExecutionBinding).not.toHaveBeenCalled();
  const repaired = await prepareDependencies(draft, updates, services, signal, {
    [dependencyUseKey(group.uses[0]!)]: author,
  });
  expect(repaired.problems).toEqual([]);
  expect(repaired.draft.root.nodes[0]!.budget.max_elapsed_millis).toBe(stepTime);
  expect(repaired.draft.root.nodes[0]!.profile_selection!.candidates.default!.profile).toEqual(
    author,
  );
  expect(api.resolveExecutionBinding).toHaveBeenCalledWith(
    author.reference.project_id,
    {
      profile: author.reference,
      capability: group.targets[0]!.kind === 'profile' ? group.targets[0]!.capability.alias : '',
      result_outcome: candidate.build.result_outcome,
    },
    expect.any(AbortSignal),
  );
});

it.each([false, true])(
  'preserves selection overhead and cheaper alternatives (multiple=%s)',
  async (multiple) => {
    const { dependencyGroups, prepareDependencies } = await import('./dependencyUpdates');
    const { choice } = factoryRoleFixture();
    const flow = factoryProfileConfigurationFixture().configuration.flow;
    const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
    void _reference;
    const node = root.nodes[0]!;
    const selection = node.profile_selection!;
    const candidate = selection.candidates.default!;
    candidate.profile.definition.budget.max_elapsed_millis = 900000;
    candidate.build.execution_contract = {
      identity: 'test-author',
      major: 1,
      digest: 'a'.repeat(64),
    };
    selection.selection_budget.elapsed_millis = 1000;
    node.budget.max_elapsed_millis = 901000;
    if (multiple) {
      const cheaper = structuredClone(candidate);
      cheaper.profile.reference = { ...cheaper.profile.reference, version: 2 };
      cheaper.profile.definition.budget.max_elapsed_millis = 300000;
      selection.candidates.cheaper = cheaper;
    }
    const draft = { root, limits: flow.limits, data_schemas: flow.data_schemas };
    expect(
      dependencyGroups(
        draft,
        [],
        [{ ...choice, execution_contract: candidate.build.execution_contract }],
      ),
    ).toEqual([]);
    const current = { identity: 'test-author', major: 2, digest: 'b'.repeat(64) };
    const group = dependencyGroups(draft, [], [{ ...choice, execution_contract: current }])[0]!;
    const api = {
      ...factoryRolesApi,
      listProfiles: vi.fn(async () => ({ items: [], next_cursor: null, total: 0 })),
      resolveExecutionBinding: vi.fn(async () => ({
        build: { ...candidate.build, execution_contract: current },
        incompatibility: null,
      })),
    };
    const repaired = await prepareDependencies(
      draft,
      [{ group, target: group.targets[0]! }],
      { api, projectId: candidate.profile.reference.project_id },
      new AbortController().signal,
    );
    expect(repaired.problems).toEqual([]);
    expect(api.listProfiles).not.toHaveBeenCalled();
    const next = repaired.draft.root.nodes[0]!;
    expect(next.budget.max_elapsed_millis).toBe(901000);
    expect(next.profile_selection!.selection_budget).toEqual(selection.selection_budget);
    expect(
      Object.values(next.profile_selection!.candidates).map(
        (item) => item.profile.definition.budget.max_elapsed_millis,
      ),
    ).toEqual(multiple ? [900000, 300000] : [900000]);
  },
);

it.each(
  ['profile', 'step'].flatMap((binding) =>
    [900000, 1200000].map((elapsed) => ({ binding, elapsed })),
  ),
)(
  'preserves narrowed requests and reconciles $elapsed ms for $binding repair',
  async ({ binding, elapsed }) => {
    const { dependencyGroups, prepareDependencies, dependencyUseKey } =
      await import('./dependencyUpdates');
    const { choice } = factoryRoleFixture();
    choice.budget.max_elapsed_millis = elapsed;
    const flow = factoryProfileConfigurationFixture().configuration.flow;
    const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
    void _reference;
    const node = root.nodes[0]!;
    node.budget.max_elapsed_millis = 901000;
    node.profile_selection!.selection_budget.elapsed_millis = 1000;
    const candidate = node.profile_selection!.candidates.default!;
    candidate.profile.definition.execution_binding = binding === 'step' ? 'step' : 'profile';
    candidate.profile.definition.budget.max_elapsed_millis = 300000;
    candidate.profile.definition.permissions.network_hosts = ['review.example'];
    candidate.profile.definition.permissions.secret_profiles = ['review-model'];
    candidate.profile.definition.permissions.mounts = [
      { root: '/workspace/scratch', mode: 'read_write' },
    ];
    candidate.build.execution_contract = {
      identity: 'test-author',
      major: 1,
      digest: 'a'.repeat(64),
    };
    for (const request of [node.permissions, root.execution.permissions, flow.limits.permissions]) {
      request.network_hosts = [];
      request.secret_profiles = [];
      request.mounts = [];
    }
    const author = structuredClone(candidate.profile);
    author.reference = { ...author.reference, version: 2, digest: 'c'.repeat(64) };
    author.definition.budget.max_elapsed_millis = elapsed;
    if (elapsed > 900000) {
      root.execution.budget.max_elapsed_millis = 901000;
      flow.limits.budget.max_elapsed_millis = 901000;
    }
    const draft = { root, limits: flow.limits, data_schemas: flow.data_schemas };
    const before = structuredClone(draft);
    const group = dependencyGroups(
      draft,
      [],
      [{ ...choice, execution_contract: candidate.build.execution_contract }],
    )[0]!;
    const api = {
      ...factoryRolesApi,
      listProfiles: vi.fn(async () => ({
        items: [
          {
            reference: author.reference,
            role: author.role,
            name: author.definition.name,
            toolchain: author.definition.toolchain,
            template: null,
          },
        ],
        next_cursor: null,
        total: 1,
      })),
      getProfile: vi.fn(async () => author),
      resolveExecutionBinding: vi.fn(async () => ({
        build: { ...candidate.build, execution_permissions: author.definition.permissions },
        incompatibility: null,
      })),
    };
    const repaired = await prepareDependencies(
      draft,
      [{ group, target: group.targets[0]! }],
      { api, projectId: author.reference.project_id },
      new AbortController().signal,
      elapsed > 900000 ? { [dependencyUseKey(group.uses[0]!)]: author } : {},
    );
    expect(repaired.problems).toEqual([]);
    expect(repaired.draft.root.nodes[0]!.budget.max_elapsed_millis).toBe(elapsed + 1000);
    if (elapsed > 900000) {
      expect(repaired.draft.root.execution.budget.max_elapsed_millis).toBeGreaterThanOrEqual(
        1201000,
      );
      expect(repaired.draft.limits.budget.max_elapsed_millis).toBeGreaterThanOrEqual(
        repaired.draft.root.execution.budget.max_elapsed_millis,
      );
    }
    expect(repaired.draft.root.nodes[0]!.profile_selection!.candidates.default!.profile).toEqual(
      author,
    );
    expect(repaired.draft.root.nodes[0]!.permissions).toEqual(before.root.nodes[0]!.permissions);
    expect(repaired.draft.root.execution.permissions).toEqual(before.root.execution.permissions);
    expect(repaired.draft.limits.permissions).toEqual(before.limits.permissions);
    expect(draft).toEqual(before);
  },
);

it('blocks duplicate automatic profile assignments and permits an explicit distinct choice', async () => {
  const { PipelineDependencies } = await import('./PipelineDependencies');
  const { choice } = factoryRoleFixture();
  choice.budget.max_elapsed_millis = 900000;
  const flow = factoryProfileConfigurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const node = root.nodes[0]!;
  node.budget.max_elapsed_millis = 900000;
  const selection = node.profile_selection!;
  const first = selection.candidates.default!;
  first.profile.definition.budget.max_elapsed_millis = 300000;
  first.build.execution_contract = { identity: 'test-author', major: 1, digest: 'a'.repeat(64) };
  const second = structuredClone(first);
  second.profile.reference = {
    ...second.profile.reference,
    id: '62000000-0000-4000-8000-000000000002',
    digest: 'b'.repeat(64),
  };
  second.profile.definition.name = 'Second old profile';
  selection.candidates.second = second;
  const author = structuredClone(first.profile);
  author.reference = {
    ...author.reference,
    id: '62000000-0000-4000-8000-000000000003',
    digest: 'c'.repeat(64),
  };
  author.definition.name = 'Author';
  author.definition.budget.max_elapsed_millis = 900000;
  const alternative = structuredClone(author);
  alternative.reference = {
    ...alternative.reference,
    id: '62000000-0000-4000-8000-000000000004',
    digest: 'd'.repeat(64),
  };
  alternative.definition.name = 'Other author';
  alternative.definition.instructions = ['Different reviewed instructions.'];
  const profiles = [author, alternative];
  const draft = { root, limits: flow.limits, data_schemas: flow.data_schemas };
  const before = structuredClone(draft);
  const roles = {
    ...factoryRolesApi,
    listCapabilities: vi.fn(async () => ({
      items: [{ ...choice, execution_contract: first.build.execution_contract! }],
      next_cursor: null,
      total: 1,
    })),
    listProfiles: vi.fn(async () => ({
      items: profiles.map((profile) => ({
        reference: profile.reference,
        role: profile.role,
        name: profile.definition.name,
        toolchain: profile.definition.toolchain,
        template: null,
      })),
      next_cursor: null,
      total: 2,
    })),
    getProfile: vi.fn(async (_project: string, id: string) =>
      profiles.find((profile) => profile.reference.id === id)!,
    ),
    resolveExecutionBinding: vi.fn(async () => ({ build: first.build, incompatibility: null })),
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
        services={{ api, projectId: first.profile.reference.project_id }}
        roles={{ api: roles, projectId: first.profile.reference.project_id }}
        disabled={false}
        onChange={onChange}
      />
    </QueryClientProvider>,
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole('button', { name: 'Update pipeline dependencies' }));
  const dialog = await screen.findByRole('dialog', { name: 'Update pipeline dependencies' });
  await waitFor(() =>
    expect(within(dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
      'disabled',
      true,
    ),
  );
  expect(
    (await within(dialog).findAllByRole('alert')).every((alert) =>
      alert.textContent?.includes('Profile already used in this step.'),
    ),
  ).toBe(true);
  expect(onChange).not.toHaveBeenCalled();
  const alternatives = await within(dialog).findAllByRole('button', { name: 'Other author · v1' });
  await waitFor(() => expect(alternatives[1]).toHaveProperty('disabled', false));
  await user.click(alternatives[1]!);
  await waitFor(() =>
    expect(within(dialog).getByRole('button', { name: 'Apply to draft' })).toHaveProperty(
      'disabled',
      false,
    ),
  );
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  expect(onChange).toHaveBeenCalledTimes(1);
  const applied = onChange.mock.calls[0]![0];
  const candidates = applied.root.nodes[0]!.profile_selection!.candidates;
  expect(candidates.default.profile.reference).toEqual(author.reference);
  expect(candidates.second.profile.reference).toEqual(alternative.reference);
  expect(draft).toEqual(before);
});
