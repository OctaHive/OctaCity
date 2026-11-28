// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router-dom';
import { afterEach, expect, it } from 'vitest';
import type { components } from '../../.generated/api/schema';
import { runFixture } from '../../tests/fixtures/factory';
import { FactoryExecutionFailureDetails } from './FactoryExecutionFailureDetails';
afterEach(cleanup);

it('links the retained role profile ceiling to its exact editor field', () => {
  const kind = 'role_profile';
  const run = runFixture();
  const definition = { id: 'flow-id', version: 2, digest: 'c'.repeat(64) };
  const source: components['schemas']['FactoryExecutionLimitSource'] = {
    kind,
    name: 'Coder',
    reference: { id: 'profile-id', project_id: run.project_id, version: 4, digest: 'd'.repeat(64) },
  };
  render(
    <RouterProvider
      router={createMemoryRouter([
        {
          path: '/',
          element: (
            <FactoryExecutionFailureDetails
              run={run}
              context={{
                node: 'implement',
                node_attempt_id: 'attempt',
                node_index: 4,
                definition,
                build_id: null,
                limits: [
                  {
                    resource: 'elapsed_millis',
                    requested: 900000,
                    effective: 300000,
                    sources: [source],
                  },
                ],
              }}
            />
          ),
        },
      ])}
    />,
  );
  const link = screen.getByRole('link', {
    name: 'Review step executor',
  });
  const url = new URL(link.getAttribute('href')!, 'https://console.test');
  expect(url.searchParams.get('flow_definition_id')).toBe(definition.id);
  expect(url.searchParams.get('flow_version')).toBe('2');
  expect(url.searchParams.get('edit_flow')).toBe(definition.id);
  expect(url.searchParams.get('focus_field')).toBe('/root/nodes/4/build');
  expect(screen.getByText(/does not prove/)).toBeTruthy();
});

function showLimits(limits: components['schemas']['FactoryExecutionFailureContext']['limits']) {
  render(
    <RouterProvider
      router={createMemoryRouter([
        {
          path: '/',
          element: (
            <FactoryExecutionFailureDetails
              run={runFixture()}
              context={{
                node: 'implementation',
                node_attempt_id: 'attempt',
                node_index: 0,
                definition: { id: 'flow', version: 1, digest: 'a'.repeat(64) },
                build_id: null,
                limits,
              }}
            />
          ),
        },
      ])}
    />,
  );
}

it('shows each unchanged allocation once under a single Limit column, including zero', () => {
  showLimits([
    { resource: 'elapsed_millis', requested: 900000, effective: 900000, sources: [] },
    { resource: 'cpu_millis', requested: 0, effective: 0, sources: [] },
  ]);
  const table = within(screen.getByRole('table', { name: 'Execution resource limits' }));
  expect(table.getAllByRole('columnheader').map((cell) => cell.textContent)).toEqual([
    'Resource',
    'Limit',
    'Limiting setting',
  ]);
  const elapsed = within(table.getByRole('row', { name: /Elapsed time/ }));
  expect(elapsed.getAllByText('900000')).toHaveLength(1);
  const cpu = within(table.getByRole('row', { name: /CPU/ }));
  expect(cpu.getAllByText('0')).toHaveLength(1);
  expect(table.queryByRole('columnheader', { name: 'Requested' })).toBeNull();
  expect(table.queryByRole('columnheader', { name: 'Effective' })).toBeNull();
});

it('compares narrowed allocations as Requested and Allowed without duplicating unchanged rows', () => {
  showLimits([
    { resource: 'elapsed_millis', requested: 900000, effective: 300000, sources: [] },
    { resource: 'cpu_millis', requested: 1000, effective: 1000, sources: [] },
  ]);
  const table = within(screen.getByRole('table', { name: 'Execution resource limits' }));
  expect(table.getAllByRole('columnheader').map((cell) => cell.textContent)).toEqual([
    'Resource',
    'Requested',
    'Limit',
    'Limiting setting',
  ]);
  const elapsed = within(table.getByRole('row', { name: /Elapsed time/ }));
  expect(elapsed.getByRole('cell', { name: '900000' })).toBeTruthy();
  expect(elapsed.getByRole('cell', { name: 'Allowed: 300000' })).toBeTruthy();
  const cpu = within(table.getByRole('row', { name: /CPU/ }));
  expect(cpu.getAllByText('1000')).toHaveLength(1);
});

it.each([false, true])(
  'labels granted and refused capacity per row regardless of order (reversed: %s)',
  (reversed) => {
    const project = runFixture().project_id;
    const limits: components['schemas']['FactoryExecutionFailureContext']['limits'] = [
      {
        resource: 'memory_bytes',
        requested: 8589934592,
        effective: 4294967296,
        sources: [
          {
            kind: 'access_profile',
            name: 'Project access',
            reference: { id: 'access', project_id: project, version: 2, digest: 'b'.repeat(64) },
          },
        ],
      },
      {
        resource: 'artifact_count',
        requested: 5,
        effective: 4,
        sources: [
          {
            kind: 'build_configuration',
            name: 'Coder capacity',
            reference: {
              id: 'coder-build',
              project_id: project,
              version: 3,
              definition_digest: 'c'.repeat(64),
            },
          },
        ],
      },
      { resource: 'cpu_millis', requested: 1000, effective: 1000, sources: [] },
    ];
    showLimits(reversed ? limits.slice().reverse() : limits);
    const table = within(screen.getByRole('table', { name: 'Execution resource limits' }));
    const memory = within(table.getByRole('row', { name: /Memory/ }));
    expect(memory.getByRole('cell', { name: 'Allowed: 4294967296' })).toBeTruthy();
    expect(memory.queryByText(/Available/)).toBeNull();
    expect(memory.getByRole('link', { name: 'Review configuration access profile' })).toBeTruthy();
    const artifacts = within(table.getByRole('row', { name: /Artifact count/ }));
    expect(artifacts.getByRole('cell', { name: 'Available: 4' })).toBeTruthy();
    expect(artifacts.queryByText(/Allowed/)).toBeNull();
    expect(artifacts.getByRole('link', { name: 'Review step executor' })).toBeTruthy();
    expect(table.getAllByRole('columnheader').map((cell) => cell.textContent)).toEqual([
      'Resource',
      'Requested',
      'Limit',
      'Limiting setting',
    ]);
    expect(within(table.getByRole('row', { name: /CPU/ })).getAllByText('1000')).toHaveLength(1);
  },
);
