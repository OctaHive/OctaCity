// @vitest-environment jsdom
import { QueryClientProvider } from '@tanstack/react-query';
import { act, cleanup, render, screen, within } from '@testing-library/react';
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

it('requires explicit published profile adoption when unchanged settings cannot satisfy a new contract', async () => {
  const { profile, choice } = factoryRoleFixture();
  const flow = factoryProfileConfigurationFixture().configuration.flow;
  const { reference: _reference, ...root } = structuredClone(flow.closure.definitions[0]!);
  void _reference;
  const binding = root.nodes[0]!.profile_selection!.candidates.default!.build;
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
      items: [
        {
          reference: replacement.reference,
          role: replacement.role,
          name: replacement.definition.name,
          toolchain: replacement.definition.toolchain,
          template: null,
        },
      ],
      total: 1,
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
        request.profile.version === 1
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
  await user.click(await within(dialog).findByRole('button', { name: 'Next settings · v2' }));
  expect(await within(dialog).findByText(/Review the new protocol\./)).toBeTruthy();
  expect(observed).toBe(draft);
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  expect(observed.root.nodes[0]!.profile_selection!.candidates.default!.profile).toEqual(
    replacement,
  );
  expect(observed.root.nodes[0]!.permissions.network_hosts).toContain('new-api.example');
});

it('reviews a schema revision and updates producer connections while retaining independent inputs and capture settings', async () => {
  const { draft, command, old } = commandFixture();
  const prior = draft.data_schemas[0]!.reference;
  const report: S['FactoryFlowDataSchema'] = {
    reference: { identity: 'new.observation', version: 'v2', digest: 'f'.repeat(64) },
    shape: {
      type: 'object',
      fields: {
        verdict: { required: true, value: { type: 'enum', values: ['passed', 'failed'] } },
      },
    },
  };
  command.execution.execution_contract = { ...old, digest: 'b'.repeat(64) };
  command.output_definition = report;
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
  draft.root.terminals.push({ key: 'independent', schema: prior });
  draft.root.data_projections = [
    { predecessor: 'verify', outcome: 'checked', successor: 'consumer', schema: prior },
  ];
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
  await within(dialog).findByText('repository-checks · v1 → v1');
  await user.click(within(dialog).getByText('Input, result and evidence contracts'));
  expect(within(dialog).getByText(/new\.observation/)).toBeTruthy();
  expect(observed).toBe(draft);
  await user.click(within(dialog).getByRole('button', { name: 'Apply to draft' }));
  expect(observed.root.nodes[0]!.outcomes[0]!.schema).toEqual(report.reference);
  expect(observed.root.nodes[0]!.build!.evidence).toEqual(command.evidence);
  expect(observed.root.nodes[0]!.build!.capture_write_paths).toEqual(['tools']);
  expect(observed.root.data_projections[0]!.schema).toEqual(report.reference);
  expect(observed.root.terminals).toEqual([
    { key: 'finished', schema: report.reference },
    { key: 'independent', schema: prior },
  ]);
  expect(observed.root.nodes[1]).toEqual(consumer);
  expect(observed.data_schemas).toContainEqual(report);
});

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
