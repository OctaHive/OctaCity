// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import type { components } from '../../../.generated/api/schema';
import { configurationFixture } from '../../../tests/fixtures/factory';
import { CommandStep } from './CommandStep';

afterEach(cleanup);

it.each([
  { replacing: false, elapsed: 180_000, budget: 180_000, disk: 4 * 1024 ** 3 },
  { replacing: true, elapsed: 45_000, budget: 60_000, disk: 1024 ** 3 },
])(
  'binds the command while honoring authored resource limits when replacing=$replacing',
  async ({ replacing, elapsed, budget, disk }) => {
    const { configuration } = configurationFixture();
    const node = structuredClone(configuration.flow.closure.definitions[0]!.nodes[0]!);
    node.kind = 'build_command';
    node.budget = {
      max_attempts: 2,
      max_elapsed_millis: 60_000,
      max_tokens: 100,
      max_cost_micro_units: 200,
      max_output_bytes: 1_048_576,
    };
    node.permissions.network_hosts = ['already-reviewed.example'];
    node.permissions.resources.elapsed_millis = 45_000;
    node.permissions.resources.disk_bytes = 1024 ** 3;
    const report = configuration.flow.data_schemas[0]!;
    node.outcomes = [{ key: 'checked', kind: 'success', schema: report.reference }];
    const ref = { identity: 'installed.checker', version: 'v1', digest: '4'.repeat(64) };
    const command: components['schemas']['FactoryAuthoringCapabilities']['commands'][number] = {
      alias: 'Repository checks',
      execution: {
        build_configuration: {
          ...configuration.reference,
          version: 2,
          definition_digest: '7'.repeat(64),
        },
        plugin: ref,
        tool: ref,
        model_or_tool: ref,
        task_digest: '5'.repeat(64),
        result_output: 'checks.json',
        result_output_kind: 'report',
      },
      output_definition: report,
      permissions: {
        ...structuredClone(node.permissions),
        network_hosts: [],
        plugins: [ref],
        resources: {
          ...node.permissions.resources,
          elapsed_millis: 180_000,
          disk_bytes: 4 * 1024 ** 3,
        },
        outputs: {
          kinds: ['artifact', 'report'],
          max_artifact_count: 1,
          max_artifact_bytes: 4_194_304,
          max_report_count: 1,
          max_report_bytes: 1_048_576,
        },
      },
    };
    node.build = replacing
      ? {
          ...command.execution,
          build_configuration: configuration.reference,
          task_digest: '6'.repeat(64),
          result_outcome: 'checked',
        }
      : null;
    const onChange = vi.fn();
    const user = userEvent.setup();
    render(<CommandStep node={node} commands={[command]} onChange={onChange} />);
    await user.click(screen.getByRole('combobox', { name: 'Installed command' }));
    await user.click(screen.getByRole('option', { name: /Repository checks/ }));
    await user.click(screen.getByRole('button', { name: 'Use command' }));
    expect(onChange).toHaveBeenCalledWith(
      expect.objectContaining({
        build: expect.objectContaining({
          build_configuration: command.execution.build_configuration,
          task_digest: command.execution.task_digest,
        }),
        permissions: expect.objectContaining({
          plugins: [ref],
          network_hosts: ['already-reviewed.example'],
          resources: expect.objectContaining({ elapsed_millis: elapsed, disk_bytes: disk }),
        }),
        budget: {
          max_attempts: 2,
          max_elapsed_millis: budget,
          max_tokens: 100,
          max_cost_micro_units: 200,
          max_output_bytes: 5_242_880,
        },
      }),
      [report],
    );
  },
);

it('labels logical commands by their contract rather than physical worker versions', async () => {
  const { configuration } = configurationFixture();
  const node = structuredClone(configuration.flow.closure.definitions[0]!.nodes[0]!);
  node.kind = 'build_command';
  const schema = configuration.flow.data_schemas[0]!;
  node.outcomes = [{ key: 'checked', kind: 'success', schema: schema.reference }];
  const ref = {
    identity: 'implementation-only',
    version: 'internal-build-200',
    digest: 'd'.repeat(64),
  };
  const command: components['schemas']['FactoryCommandAuthoringContract'] = {
    alias: 'Repository checks',
    execution: {
      execution_contract: { identity: 'repository-checks', major: 2, digest: 'a'.repeat(64) },
      build_configuration: { ...configuration.reference, version: 73 },
      tool: ref,
      plugin: ref,
      model_or_tool: ref,
      task_digest: 'b'.repeat(64),
      result_output: 'checks.json',
      result_output_kind: 'report',
    },
    output_definition: schema,
  };
  render(<CommandStep node={node} commands={[command]} onChange={vi.fn()} />);
  const user = userEvent.setup();
  await user.click(screen.getByRole('combobox', { name: 'Installed command' }));
  expect(
    screen.getByRole('option', { name: 'Repository checks · repository-checks · v2' }),
  ).toBeTruthy();
  expect(screen.queryByText(/internal-build-200/)).toBeNull();
});
